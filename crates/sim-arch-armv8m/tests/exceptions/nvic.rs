//! The author's tests of the NVIC's registers (specs/architecture/interrupts.md, "The parts built"): `NVIC_ISERn`,
//! `NVIC_ICERn`, `NVIC_ISPRn`, `NVIC_ICPRn`, and `NVIC_IPRn` as a program reads and writes them, ICSR's fields of the
//! interrupts, the words past the core's interrupts, which are bus faults where the board reads zero, cores of other
//! counts and priority bits than the board's, and the exception that a store makes due, taken at the boundary after it.
//! Each scenario runs once to its halt in one run and once cut at every cycle, and ends alike, and the state's counts
//! of interrupts are compared with a recount. Every expected value is worked out by hand from the rule of DDI0553 rB.z
//! cited at its test, or from the board's answer at its place in the spike's report
//! (specs/planned/interrupts/spikes/board-programs.md at f1260dc14, here "the spike"), never taken from a run of the
//! code. The cycles are the test's cost classes: SVC and BKPT 3, an entry 12, others 1.

use super::interrupts::{Nvic, TABLE, assert_counted, board};
use super::{
    BFARVALID, BKPT, BX_LR, CODE, FORCED, HARD_FAULT, MSP, Machine, PRECISERR, SV_CALL, T, handler,
};
use sim::{CoreState, Moved, Translate};
use sim_arch_armv8m::{Armv8mState, Stop};
use sim_engine::__private::stats;
use sim_test_support::allocations;

/// The registers' first words [DDI0553 rB.z §D1.2.186 p.1770, §D1.2.183 p.1767, §D1.2.187 p.1771, §D1.2.184 p.1768,
/// §D1.2.185 p.1769], and ICSR [§D1.2.126 p.1675].
const ISER: u32 = 0xE000_E100;
const ICER: u32 = 0xE000_E180;
const ISPR: u32 = 0xE000_E200;
const ICPR: u32 = 0xE000_E280;
const IPR: u32 = 0xE000_E400;
const ICSR: u32 = 0xE000_ED04;
/// ICSR's PENDSVSET, ISRPENDING, and RETTOBASE [§D1.2.126 p.1676-1679].
const PENDSVSET: u32 = 1 << 28;
const ISRPENDING: u32 = 1 << 22;
const RETTOBASE: u32 = 1 << 11;

/// The exception numbers of `PendSV` and of interrupt 0 [§B3.9 p.80].
const PEND_SV: u32 = 14;
const IRQ0: u32 = 16;

/// The single accesses of r0 at \[r1\] (T1): STR, STRH, STRB, LDR, LDRH, and LDRB; NOP; MOVS r2, #9.
const STR: u16 = 0x6008;
const STRH: u16 = 0x8008;
const STRB: u16 = 0x7008;
const LDR: u16 = 0x6808;
const LDRH: u16 = 0x8808;
const LDRB: u16 = 0x7808;
const NOP: u16 = 0xBF00;
const MOVS_R2_9: u16 = 0x2209;

/// The machine of `build` once it halts, and the pc, in one run and by runs cut at every cycle, which end the same.
fn halted(build: &dyn Fn() -> Machine) -> (Machine, u32) {
    let mut whole = build();
    let pc = whole.halt();
    let mut cut = build();
    let mut end = CoreState::Running;
    while end == CoreState::Running {
        assert!(cut.cycles < 10_000, "a halt");
        end = cut.run(1);
    }
    let stop = Stop::Halted;
    assert_eq!(end, CoreState::Stopped { stop, pc }, "cut");
    assert_eq!((cut.state(), cut.cycles), (whole.state(), whole.cycles));
    assert_counted(whole.state());
    (whole, pc)
}

/// The machine of `core` once it halts, r0 `value` and r1 `addr`, in the state that `setup` leaves.
fn ran(
    core: Nvic<'_>,
    (addr, value): (u32, u32),
    setup: &dyn Fn(&mut Armv8mState),
) -> (Machine, u32) {
    halted(&|| {
        let mut m = core.machine();
        let s = m.state_mut();
        setup(s);
        (s.r[0], s.r[1]) = (value, addr);
        m
    })
}

/// The board's core: 126 interrupts, 4 priority bits (the spike, "The options").
const fn on_board(code: &[u16]) -> Nvic<'_> {
    of(126, code)
}

/// A core of `count` interrupts and 4 priority bits.
const fn of(count: u16, code: &[u16]) -> Nvic<'_> {
    Nvic {
        count,
        bits: 4,
        code,
        handlers: &[],
    }
}

/// `core` with the program `program`.
const fn with<'a>(core: Nvic<'a>, program: &'a [u16]) -> Nvic<'a> {
    Nvic {
        code: program,
        ..core
    }
}

/// The machine once `access` at `addr` with r0 `value` completes on `core`, whose program it becomes, no exception
/// taken.
fn accessed(
    core: Nvic<'_>,
    access: u16,
    at: (u32, u32),
    setup: &dyn Fn(&mut Armv8mState),
) -> Machine {
    let access_then_halt = &[access, BKPT];
    let (m, pc) = ran(with(core, access_then_halt), at, setup);
    assert_eq!(pc, CODE + 2, "{access:#x} at {:#x}", at.0);
    m
}

/// What the load `access` at `addr` gives.
fn loaded(core: Nvic<'_>, access: u16, addr: u32, setup: &dyn Fn(&mut Armv8mState)) -> u32 {
    accessed(core, access, (addr, 0xDEAD_BEEF), setup).state().r[0]
}

/// The access `access` at `addr` is a precise bus fault with its address in BFAR [§D1.2.7 p.1467-1469], and leaves the
/// interrupts as they were.
fn refused(core: Nvic<'_>, access: u16, addr: u32, setup: &dyn Fn(&mut Armv8mState)) {
    let access_then_halt = &[access, BKPT];
    let before = {
        let mut m = core.machine();
        setup(m.state_mut());
        *m.state()
    };
    let (m, pc) = ran(with(core, access_then_halt), (addr, 0xFFFF_FFFF), setup);
    let at = format!("{access:#x} at {addr:#x} of {}", core.count);
    assert_eq!(pc, handler(HARD_FAULT), "{at}");
    let s = m.state();
    let fault = (s.cfsr, s.hfsr, s.bfar, s.r[0]);
    let expected = (PRECISERR | BFARVALID, FORCED, addr, 0xFFFF_FFFF);
    assert_eq!(fault, expected, "{at}");
    assert!(s.interrupts == before.interrupts, "{at}");
}

/// PRIMASK set, which holds every interrupt [§B3.13 p.94].
fn masked(s: &mut Armv8mState) {
    s.primask = 1;
}

// ---- the five registers ----

/// `NVIC_ISERn`: a write of 1 enables, of 0 does nothing, and a read gives the enable bits [§D1.2.186 p.1770];
/// `NVIC_ICERn`: a write of 1 disables, a read gives the same bits [§D1.2.183 p.1767]. Each word is its interrupts'.
#[test]
fn the_enable_registers_set_and_clear_and_read_the_enable_bits() {
    let held = |s: &mut Armv8mState| s.enable_interrupts(1, 0x00FF_0F0F);
    for word in [ISER + 4, ICER + 4] {
        assert_eq!(loaded(on_board(&[]), LDR, word, &held), 0x00FF_0F0F);
    }
    for word in [ISER, ICER + 8] {
        assert_eq!(loaded(on_board(&[]), LDR, word, &held), 0);
    }
    for (addr, value, after) in [
        (ISER + 4, 0xF000_00F0, 0xF0FF_0FFF),
        (ISER + 4, 0, 0x00FF_0F0F),
        (ICER + 4, 0xF00F_000F, 0x00F0_0F00),
        (ICER + 4, 0, 0x00FF_0F0F),
        (ISER, u32::MAX, 0x00FF_0F0F),
    ] {
        let m = accessed(on_board(&[]), STR, (addr, value), &held);
        let enabled = m.state().interrupts.enabled(1);
        assert_eq!(enabled, after, "{value:#x} at {addr:#x}");
    }
}

/// `NVIC_ISPRn`: a write of 1 pends, of 0 does nothing, and a read gives the pending bits [§D1.2.187 p.1771];
/// `NVIC_ICPRn`: a write of 1 clears, a read gives the same bits [§D1.2.184 p.1768]. Enabled or not.
#[test]
fn the_pending_registers_set_and_clear_and_read_the_pending_bits() {
    let held = |s: &mut Armv8mState| {
        masked(s);
        s.enable_interrupts(2, 0x0000_FFFF);
        s.pend_interrupts(2, 0x00FF_0F0F);
    };
    for word in [ISPR + 8, ICPR + 8] {
        assert_eq!(loaded(on_board(&[]), LDR, word, &held), 0x00FF_0F0F);
    }
    for word in [ISPR + 4, ICPR + 12] {
        assert_eq!(loaded(on_board(&[]), LDR, word, &held), 0);
    }
    for (addr, value, after) in [
        (ISPR + 8, 0xF000_00F0, 0xF0FF_0FFF),
        (ISPR + 8, 0, 0x00FF_0F0F),
        (ICPR + 8, 0xF00F_000F, 0x00F0_0F00),
        (ICPR + 8, 0, 0x00FF_0F0F),
        (ICPR, u32::MAX, 0x00FF_0F0F),
    ] {
        let m = accessed(on_board(&[]), STR, (addr, value), &held);
        let pending = m.state().interrupts.pending(2);
        assert_eq!(pending, after, "{value:#x} at {addr:#x}");
    }
}

/// `NVIC_IPRn`: a byte per interrupt, its implemented bits kept [§D1.2.185 p.1769]: with 4 bits as the board does (the
/// spike, "The options"), and with 3 and with 8.
#[test]
fn the_priority_registers_keep_the_implemented_bits() {
    for (bits, kept) in [(4, 0xF0F0_F0F0), (3, 0xE0E0_E0E0), (8, 0xFFFF_FFFF)] {
        let core = Nvic {
            bits,
            ..on_board(&[])
        };
        let m = accessed(core, STR, (IPR + 0x30, u32::MAX), &|_| {});
        let i = &m.state().interrupts;
        let words = [i.priorities(11), i.priorities(12), i.priorities(13)];
        assert_eq!(words, [0, kept, 0], "{bits}");
    }
    let read = loaded(on_board(&[]), LDR, IPR + 0x30, &|s| {
        s.set_priorities(12, 0x1020_3040, u32::MAX);
    });
    assert_eq!(read, 0x1020_3040);
}

/// A byte or a halfword acts on its lanes of the word alone, also at the registers of words, whose narrow access is
/// UNPREDICTABLE, as on the board (the spike, "The accesses"): 0xF0 to the second byte of `NVIC_ISER0` enables the
/// interrupts 12 to 15.
#[test]
fn a_narrow_access_of_the_nvic_is_its_lanes() {
    let core = on_board(&[]);
    let stored = |access: u16, addr: u32, value: u32, setup: &dyn Fn(&mut Armv8mState)| {
        accessed(core, access, (addr, value), setup)
    };
    let m = stored(STRB, ISER + 1, 0xFFFF_FFF0, &|_| {});
    assert_eq!(m.state().interrupts.enabled(0), 0xF000);
    let all = |s: &mut Armv8mState| {
        masked(s);
        s.enable_interrupts(0, u32::MAX);
        s.pend_interrupts(0, u32::MAX);
        s.set_priorities(2, 0x1020_3040, u32::MAX);
    };
    let m = stored(STRH, ICER + 2, 0xFFFF_8001, &all);
    assert_eq!(m.state().interrupts.enabled(0), 0x7FFE_FFFF);
    let m = stored(STRB, ICPR + 3, 0x81, &all);
    assert_eq!(m.state().interrupts.pending(0), 0x7EFF_FFFF);
    let m = stored(STRH, ISPR, 0xFFFF_0102, &masked);
    assert_eq!(m.state().interrupts.pending(0), 0x0102);
    let m = stored(STRB, IPR + 9, 0xFFFF_FFA7, &all);
    assert_eq!(m.state().interrupts.priorities(2), 0x1020_A040);
    for (access, addr, value) in [
        (LDRB, IPR + 11, 0x10),
        (LDRH, IPR + 8, 0x3040),
        (LDRB, ISER + 3, 0xFF),
        (LDRH, ICPR + 2, 0xFFFF),
    ] {
        assert_eq!(loaded(core, access, addr, &all), value, "{addr:#x}");
    }
}

/// The offset of a register's last word that holds an interrupt, and the word's bits that exist.
type Last = (u32, u32);

/// Counts of interrupts, each with the last word of the registers of a bit per interrupt, and of `NVIC_IPRn`.
const COUNTS: [(u16, Last, Last); 6] = [
    (1, (0, 0x1), (0, 0x0000_00F0)),
    (4, (0, 0xF), (0, 0xF0F0_F0F0)),
    (32, (0, u32::MAX), (0x1C, 0xF0F0_F0F0)),
    (33, (4, 0x1), (0x20, 0x0000_00F0)),
    (126, (12, 0x3FFF_FFFF), (0x7C, 0x0000_F0F0)),
    (496, (60, 0xFFFF), (0x1EC, 0xF0F0_F0F0)),
];

/// The bits of an interrupt past the count read as zero and ignore a write [§B12.2 p.294, RSGCR], 126 and 127 on the
/// board (the spike, "The options").
#[test]
fn the_bits_past_the_count_are_reserved() {
    for (count, (word, bits), (priority, kept)) in COUNTS {
        for (addr, read) in [
            (ISER + word, bits),
            (ISPR + word, bits),
            (IPR + priority, kept),
        ] {
            let code = &[STR, LDR, BKPT];
            let (m, pc) = ran(of(count, code), (addr, u32::MAX), &masked);
            assert_eq!((pc, m.state().r[0]), (CODE + 4, read), "{count} {addr:#x}");
        }
    }
}

/// A word past the last that holds an interrupt isn't built, a bus fault (specs/architecture/interrupts.md, "The
/// parts built"), where the board reads zero (the spike, "The accesses"): the next word of each register, and its last
/// one; and all of them on a core without interrupts.
#[test]
fn a_word_past_the_count_is_a_bus_fault() {
    for (count, (word, _), (priority, _)) in COUNTS {
        for (base, word, last) in [
            (ISER, word, 60),
            (ICER, word, 60),
            (ISPR, word, 60),
            (ICPR, word, 60),
            (IPR, priority, 0x1EC),
        ] {
            // Of a core with 496 interrupts, each last word is built.
            for past in [word + 4, last].into_iter().filter(|&at| at != word) {
                refused(of(count, &[]), LDR, base + past, &masked);
                refused(of(count, &[]), STR, base + past, &masked);
            }
        }
    }
    for addr in [ISER, ICER, ISPR, ICPR, IPR] {
        refused(of(0, &[]), LDRB, addr + 3, &masked);
        refused(of(0, &[]), STRH, addr, &masked);
    }
}

/// The NVIC's registers that aren't built are bus faults (specs/architecture/interrupts.md, "The parts built"): ICTR,
/// `NVIC_IABR0` [§D1.2.182 p.1766], `NVIC_ITNS0` [§D1.2.188 p.1773], and STIR; so are the gaps between the built ones.
#[test]
fn a_register_of_the_nvic_that_is_not_built_is_a_bus_fault() {
    for addr in [
        0xE000_E004,
        0xE000_E0FC,
        0xE000_E140,
        0xE000_E1C0,
        0xE000_E240,
        0xE000_E2C0,
        0xE000_E300,
        0xE000_E380,
        0xE000_E3FC,
        0xE000_E5F0,
        0xE000_EF00,
    ] {
        refused(of(496, &[]), LDR, addr, &masked);
        refused(of(496, &[]), STR, addr, &masked);
    }
}

/// An unprivileged access is a bus fault [§B8.2 p.267], the register unchanged (the spike, "The accesses").
#[test]
fn an_unprivileged_access_of_the_nvic_is_a_bus_fault() {
    let unprivileged = |s: &mut Armv8mState| {
        s.control = 1;
        s.enable_interrupts(0, 0xFF00);
    };
    for addr in [ISER, ICER, ISPR, ICPR, IPR + 8] {
        refused(on_board(&[]), LDR, addr, &unprivileged);
        refused(on_board(&[]), STR, addr, &unprivileged);
        refused(on_board(&[]), STRB, addr + 1, &unprivileged);
    }
}

// ---- ICSR ----

/// ISRPENDING is 1 while an interrupt pends [§D1.2.126 p.1678], also a disabled one, which VECTPENDING, the pending and
/// enabled exception of the highest priority [§D1.2.126 p.1679], doesn't name (the spike's program `nvic`, `400000`);
/// `PendSV` alone leaves ISRPENDING 0.
#[test]
fn icsr_reads_the_interrupts_that_pend() {
    let read = |setup: &dyn Fn(&mut Armv8mState)| {
        loaded(on_board(&[]), LDR, ICSR, &|s| {
            masked(s);
            setup(s);
        })
    };
    assert_eq!(read(&|s| s.pend_interrupts(3, 1 << 29)), ISRPENDING);
    let named = |s: &mut Armv8mState| {
        s.pend_interrupts(3, 1 << 29 | 1 << 28);
        s.enable_interrupts(3, 1 << 29);
        s.pending |= 1 << PEND_SV;
        s.shpr[2] = 0x40 << 16;
    };
    let word = ISRPENDING | PENDSVSET;
    assert_eq!(read(&named), word | (IRQ0 + 125) << 12);
    let after = |s: &mut Armv8mState| {
        named(s);
        s.set_priorities(31, 0x8000, 0xFF00);
    };
    assert_eq!(read(&after), word | PEND_SV << 12);
    let pend_sv = |s: &mut Armv8mState| s.pending |= 1 << PEND_SV;
    assert_eq!(read(&pend_sv), PENDSVSET | PEND_SV << 12);
}

/// In a handler RETTOBASE is 1 with one exception active and 0 with more [§D1.2.126 p.1679], interrupts counted: one
/// interrupt, two, four, and one beside a system exception. VECTACTIVE is IPSR's 9 bits.
#[test]
fn icsr_reads_whether_one_exception_alone_is_active() {
    for (interrupts, system, base) in [
        (1 << 20, 0, RETTOBASE),
        (1 << 20 | 1 << 21, 0, 0),
        (0xF << 20, 0, 0),
        (1 << 20, 1 << SV_CALL, 0),
    ] {
        let word = loaded(of(496, &[]), LDR, ICSR, &|s| {
            s.activate_interrupts(8, interrupts);
            s.active |= system;
            s.ipsr = IRQ0 + 256 + 20;
        });
        assert_eq!(word, base | (IRQ0 + 276), "{interrupts:#x} {system:#x}");
    }
}

// ---- a store that makes an interrupt due ----

/// The three stores that make interrupt 40 due: the enable of a pending one, the pend of an enabled one, and a priority
/// above BASEPRI: the access, its address and value, and the state before it.
type Store = (u16, (u32, u32), fn(&mut Armv8mState));

const DUE: [Store; 3] = [
    (STR, (ISER + 4, 1 << 8), |s| {
        s.pend_interrupts(1, 1 << 8);
    }),
    (STR, (ISPR + 4, 1 << 8), |s| {
        s.enable_interrupts(1, 1 << 8);
    }),
    (STRB, (IPR + 40, 0x20), |s| {
        s.enable_interrupts(1, 1 << 8);
        s.pend_interrupts(1, 1 << 8);
        s.set_priorities(10, 0x80, 0xFF);
        s.basepri = 0x40;
    }),
];

/// A store that makes an interrupt due is followed by its entry at the boundary after it [§B3.13 p.93, RRGCH], in the
/// same run, its return address the next instruction's [§B3.18 p.105]: in a block's middle, and as the last of the 48
/// instructions of a block; the program goes on after the return.
#[test]
fn a_store_that_makes_an_interrupt_due_is_followed_by_its_entry() {
    let n = IRQ0 + 40;
    for (store, at, setup) in DUE {
        for before in [1, 47] {
            let mut code = vec![NOP; before];
            code.extend([store, MOVS_R2_9, BKPT]);
            let next = CODE + 2 * u32::try_from(before + 1).expect("a short program");
            let (m, pc) = ran(on_board(&code), at, &setup);
            assert_eq!((pc, m.state().ipsr, m.state().r[2]), (handler(n), n, 0));
            assert_eq!(m.frame(MSP - 0x20)[6..], [next, T]);
            assert_eq!((m.state().pending, m.state().active), (0, 1 << 16));
            assert_eq!(m.cycles, u64::from(next - CODE) / 2 + 12 + 3);
            let returning = Nvic {
                handlers: &[(n, &[BX_LR])],
                ..on_board(&code)
            };
            let (m, pc) = ran(returning, at, &setup);
            assert_eq!((pc, m.state().r[2]), (next + 2, 9));
            assert_eq!((m.state().pending, m.state().active), (0, 0));
        }
    }
}

/// A store after which nothing is due returns as any store: the run enters the generated code as often as with a store
/// into the RAM, and the interrupt pends.
#[test]
fn a_store_that_makes_no_interrupt_due_stays_in_its_block() {
    let entries = |addr: u32, setup: fn(&mut Armv8mState)| {
        let mut m = board(&[STR, BKPT], &[]);
        let s = m.state_mut();
        setup(s);
        (s.r[0], s.r[1]) = (1 << 8, addr);
        assert_eq!(m.halt(), CODE + 2);
        stats(&m.translator).entries
    };
    let plain = entries(MSP, |_| {});
    // The pend of a disabled one, the enable of one that doesn't pend, and the pend of an enabled one under PRIMASK.
    assert_eq!(entries(ISPR + 4, |_| {}), plain);
    assert_eq!(entries(ISER + 4, |_| {}), plain);
    let enabled = |s: &mut Armv8mState| {
        masked(s);
        s.enable_interrupts(1, 1 << 8);
    };
    assert_eq!(entries(ISPR + 4, enabled), plain);
}

/// A loop of stores that pend an interrupt, whose handler returns, and of lines that rise and fall between the runs:
/// once warm, neither allocates (coding-guidelines.md, "Runtime hygiene").
#[test]
fn a_steady_state_of_interrupts_allocates_nothing() {
    // STR r0, [r1]; B to it (T2, -6).
    let mut m = board(&[STR, 0xE7FD], &[(IRQ0 + 40, &[BX_LR])]);
    let s = m.state_mut();
    s.enable_interrupts(1, 0xFFFF_FFFF);
    (s.r[0], s.r[1]) = (1 << 8, ISPR + 4);
    m.set_word(TABLE + 4 * (IRQ0 + 41), handler(IRQ0 + 40) | 1);
    let turns = |m: &mut Machine| {
        for _ in 0..50 {
            m.core.arch_mut().input(41, Moved::Pulsed);
            assert_eq!(m.run(500), CoreState::Running);
        }
    };
    turns(&mut m);
    let counted = allocations(|| turns(&mut m));
    assert_eq!(counted, 0);
    assert_counted(m.state());
}

/// A core whose count is one past a word's 32 has the second word of each array of a bit per interrupt, which holds its
/// last interrupt [§D1.2.186 p.1770, §D1.2.183 p.1767, §D1.2.187 p.1771, §D1.2.184 p.1768].
#[test]
fn the_word_of_one_interrupt_past_a_word_is_built() {
    let set = |s: &mut Armv8mState| {
        masked(s);
        s.enable_interrupts(1, 1);
        s.pend_interrupts(1, 1);
    };
    for array in [ISER, ICER, ISPR, ICPR] {
        assert_eq!(loaded(of(33, &[]), LDR, array + 4, &set), 1, "{array:#x}");
    }
}
