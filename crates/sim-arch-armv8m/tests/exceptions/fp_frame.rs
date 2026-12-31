//! The author's tests of an exception's entry and return with an FP frame (specs/planned/floating-point/fp-context.md,
//! "Tests that decide done"), on a core with `Fpv5Single`: the context stored at once, what an entry records for the
//! lazy save, the derived exceptions of an entry and the faults of a return, CLRONRET, and two contexts that a switch
//! and an interrupt keep. Each program runs whole, cut at every cycle, and, where its test says no other, split in two
//! at each cycle, and ends alike. Every expected value is worked out by hand from the pseudocode of DDI0553 rB.z, never
//! taken from a run of the code: `PushStack` [§E2.1.335 p.2061-2062], `UpdateFPCCR` [§E2.1.418 p.2086-2087],
//! `ExceptionReturn` [§E2.1.121 p.1972-1973], `PopStack` [§E2.1.330 p.2056-2058], and `HandleExceptionTransitions`
//! [§E2.1.196 p.2011-2013]. The cycles are the test's cost classes: SVC, BKPT, and a raise 3, an entry 12, one that
//! stores an FP context 40, a return 10, one that loads one 35, BX 3, the lazy save 17, others 1. The encodings were
//! checked with the pinned `arm-none-eabi-as`.

use super::below_scs::{self, BELOW, BELOW_SIZE};
use super::fp::{built, halted, on};
use super::interrupts::board;
use super::lazy::{
    BFRDY, BUS_FAULT, BUSFAULTENA, ENABLED, FPCA, FPDSCR, FPSCR, HFRDY, LSPACT, LSPERR, NOWHERE,
    PEND_SV, PRIVILEGED, SPLIMVIOL, STKOF, THREAD, TWO, UFRDY, USER, USGFAULTENA, VMOV, context,
    everywhere, frame_words, halts, saved, words,
};
use super::{
    BKPT, BX_LR, CODE, FORCED, HARD_FAULT, INVPC, LOCKUP, MSP, Machine, NOCP, PSP, RAM, RAM_SIZE,
    SV_CALL, SVC, T, UDF, handler, machine,
};
use sim::{CoreState, Translate};
use sim_arch_armv8m::{Armv8mState, Fpu, Stop};

/// FPCCR.ASPEN alone, LSPEN 0; CLRONRET; and MMRDY [§D1.2.100 p.1633-1638].
const AT_ONCE: u32 = 1 << 31;
const CLRONRET: u32 = 1 << 28;
const MMRDY: u32 = 1 << 5;
/// CONTROL's nPRIV and SPSEL [§D1.2.29 p.1517].
const NPRIV: u32 = 1;
const SPSEL: u32 = 2;
/// BFSR's UNSTKERR and STKERR [§D1.2.7 p.1467-1469], and SHCSR's MEMFAULTENA [§D1.2.233 p.1836].
const UNSTKERR: u32 = 1 << 11;
const STKERR: u32 = 1 << 12;
const MEMFAULTENA: u32 = 1 << 16;
/// `EXC_RETURN` of an FP frame: to Thread mode on the main and on the process stack, and to Handler mode [§D1.2.96
/// p.1628-1629].
const FP_MSP: u32 = 0xFFFF_FFA8;
const FP_PSP: u32 = 0xFFFF_FFAC;
const FP_HANDLER: u32 = 0xFFFF_FFA0;
/// The first address behind the RAM, and the FP words of a frame that SVC stacks from SP at `MSP`.
const END: u32 = RAM + RAM_SIZE;
const WORDS: u32 = MSP - 0x48;

/// MOVS r4, #7.
const MOVS_R4_7: u16 = 0x2407;
/// ICSR and its PENDSVSET [§D1.2.126 p.1675-1676].
const ICSR: u32 = 0xE000_ED04;
const PENDSVSET: u32 = 1 << 28;

/// What a case sets in the state.
type Setup = fn(&mut Armv8mState);

/// A thread with an FP context, FPCCR `fpccr`.
fn with(fpccr: u32) -> impl Fn(&mut Armv8mState) {
    move |s| {
        context(s);
        s.fp.set_fpccr(fpccr);
    }
}

/// SVC; BKPT with the handlers `handlers`, from the state `setup` leaves, to the halt at `pc`.
fn svc(handlers: &[(u32, &[u16])], pc: u32, setup: impl Fn(&mut Armv8mState)) -> Machine {
    halts(everywhere(|| built(&[SVC, BKPT], handlers, &setup)), pc)
}

/// The machine without the fast path, whose every access is the engine's.
fn slow(mut m: Machine) -> Machine {
    m.translator = sim_engine::__private::without_fast_path().expect("a translator");
    m
}

/// S0 to S15 and FPSCR cleared, S16 to S31 the thread's.
fn cleared() -> [u32; 32] {
    core::array::from_fn(|k| if k < 16 { 0 } else { words()[k] })
}

// ---- the entry with LSPEN 0 ----

/// SVC whose handler's VMOV makes a context of its own, and the return, which loads the thread's, from FPCCR `fpccr`,
/// with the fast path or without: the context is in the frame, and the word at 0x64 isn't written. `cycles` are the
/// entry's and the save's, `after` FPCCR at the end.
fn stored_and_loaded(fast: bool, fpccr: u32, cycles: u64, after: u32) {
    let handler_code = [&VMOV[..], &[BX_LR]].concat();
    let build = || {
        let mut m = built(&[SVC, BKPT], &[(SV_CALL, &handler_code)], with(fpccr));
        m.set_word(MSP - 4, 0x5555);
        if fast { m } else { slow(m) }
    };
    let m = halts(everywhere(build), CODE + 2);
    let s = m.state();
    assert_eq!(saved(&m, WORDS), frame_words());
    assert_eq!(m.word(MSP - 4), 0x5555);
    assert_eq!((s.fp.s(), s.fp.fpscr()), (words(), FPSCR));
    assert_eq!((s.sp, s.control, s.fp.fpccr()), (MSP, FPCA, after));
    assert_eq!(m.cycles, 3 + cycles + 1 + 3 + 35 + 3);
}

/// LSPEN 0 stores the context at once (lines 55-64) and reserves nothing: FPCCR stays, and the handler's VMOV saves
/// nothing.
#[test]
fn an_entry_without_lazy_stacking_stores_the_context() {
    stored_and_loaded(true, AT_ONCE, 40, AT_ONCE);
}

/// The same by the engine's access of each word.
#[test]
fn an_entry_without_lazy_stacking_stores_the_context_by_the_engine_s_access() {
    stored_and_loaded(false, AT_ONCE, 40, AT_ONCE);
}

/// With LSPEN 1 the entry reserves the words, and the handler's VMOV saves them.
#[test]
fn an_entry_with_lazy_stacking_leaves_the_store_to_the_save() {
    stored_and_loaded(true, ENABLED, 12 + 17, ENABLED | THREAD | HFRDY);
}

/// What the handler sees where the entry stored the context: the frame's `EXC_RETURN`, FPCAR as it was, and its VMOV's
/// new context.
#[test]
fn a_handler_after_a_stored_context_has_none() {
    let handler_code = [&VMOV[..], &[BKPT]].concat();
    let m = svc(
        &[(SV_CALL, &handler_code)],
        handler(SV_CALL) + 4,
        with(AT_ONCE),
    );
    let s = m.state();
    assert_eq!((s.sp, s.lr, s.control), (MSP - 0x68, FP_MSP, FPCA));
    assert_eq!((s.fp.fpcar(), s.fp.fpccr()), (0, AT_ONCE));
    assert_eq!((s.fp.s()[1], s.fp.fpscr()), (TWO, FPDSCR));
}

/// A store of the FP words that faults, the third, at the RAM's end: STKERR, which escalates and beats `SVCall`; the
/// words before it are stored, SP is the frame, `FType` is 0, and the entry costs the basic frame's.
#[test]
fn an_fp_word_s_store_that_faults_is_stkerr() {
    let m = svc(&[], handler(HARD_FAULT), |s| {
        with(AT_ONCE)(s);
        s.sp = END + 0x40;
    });
    let s = m.state();
    assert_eq!((s.cfsr, s.hfsr, s.pending), (STKERR, FORCED, 1 << SV_CALL));
    assert_eq!((s.sp, s.lr, s.control), (END - 0x28, FP_MSP, 0));
    assert_eq!(m.frame(END - 0x28)[6..], [CODE + 2, T]);
    assert_eq!([m.word(END - 8), m.word(END - 4)], [0xB000, 0xB001]);
    assert_eq!((s.fp.s(), s.fp.fpccr()), (words(), AT_ONCE));
    assert_eq!(m.cycles, 3 + 12 + 3);
}

/// CP10 refused to the interrupted code, by CPACR and by its privilege: NOCP after the basic frame's stores (line 57),
/// no FP word stored.
#[test]
fn an_entry_that_stores_refuses_a_context_without_cp10() {
    for (cpacr, control) in [(0, 0), (0xA << 20, 0), (PRIVILEGED, NPRIV)] {
        let m = svc(&[], handler(HARD_FAULT), |s| {
            with(AT_ONCE)(s);
            s.fp.set_cpacr(cpacr);
            s.control |= control;
        });
        let s = m.state();
        assert_eq!((s.cfsr, s.hfsr), (NOCP, FORCED), "{cpacr:x}");
        assert_eq!((s.sp, s.lr), (MSP - 0x68, FP_MSP), "{cpacr:x}");
        assert_eq!((s.pending, s.control), (1 << SV_CALL, control));
        assert_eq!(m.frame(MSP - 0x68)[6..], [CODE + 2, T], "{cpacr:x}");
        assert_eq!(saved(&m, WORDS), [0; 17], "{cpacr:x}");
        assert_eq!(m.cycles, 3 + 12 + 3, "{cpacr:x}");
    }
}

/// CP10 on for privileged code alone lets the context of a privileged thread be stored, and of Handler mode, which is
/// privileged whatever nPRIV says.
#[test]
fn an_entry_that_stores_lets_privileged_code_have_cp10() {
    for control in [0, NPRIV] {
        let m = halts(
            everywhere(|| {
                built(&[UDF], &[], |s| {
                    with(AT_ONCE)(s);
                    s.fp.set_cpacr(PRIVILEGED);
                    s.control |= control;
                    (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL);
                })
            }),
            handler(HARD_FAULT),
        );
        assert_eq!(m.state().lr, FP_HANDLER);
        assert_eq!(saved(&m, WORDS), frame_words());
        assert_eq!(m.cycles, 3 + 40 + 3);
    }
    let m = svc(&[], handler(SV_CALL), |s| {
        with(AT_ONCE)(s);
        s.fp.set_cpacr(PRIVILEGED);
    });
    assert_eq!(saved(&m, WORDS), frame_words());
}

/// Below the limit no word is stored, and a refused CP10 isn't recorded: STKOF alone, as on the board
/// (`fp-entry/refused-below` of tests/vectors/programs), where lines 57 and 95-96 have NOCP beside it and rule RVNSK lets
/// the entry abandon its stacking [§B3.19 p.108].
#[test]
fn an_entry_below_the_limit_records_stkof_alone() {
    let limit = MSP - 0x10;
    for (fpccr, cpacr, cfsr) in [
        (AT_ONCE, 0xF << 20, STKOF),
        (AT_ONCE, 0, STKOF),
        (ENABLED, 0, STKOF),
    ] {
        let m = svc(&[], handler(HARD_FAULT), |s| {
            with(fpccr)(s);
            s.fp.set_cpacr(cpacr);
            s.limits.set_msplim(limit);
        });
        let s = m.state();
        assert_eq!((s.cfsr, s.hfsr), (cfsr, FORCED), "{fpccr:x} {cpacr:x}");
        assert_eq!((s.sp, s.lr), (limit, FP_MSP), "{fpccr:x} {cpacr:x}");
        assert_eq!(m.frame(MSP - 0x20), [0; 8], "{fpccr:x} {cpacr:x}");
        assert_eq!(m.cycles, 3 + 12 + 3, "{fpccr:x} {cpacr:x}");
    }
}

/// The limit inside the FP frame, by both ways of the FP words, with CP10 on and off: the return address and the xPSR are
/// stored where they lie at or above it, and no other word, of R0 to LR and of the FP words, though these lie above it too
/// (`fp-choices/limit-fp-8`, `limit-inside`, `limit-inside-at-once`, `limit-words`, and `refused-inside` of
/// tests/vectors/programs).
#[test]
fn an_fp_entry_below_the_limit_stores_the_return_address_and_the_xpsr_alone() {
    let frame = MSP - 0x68;
    for (fpccr, cpacr) in [(ENABLED, 0xF << 20), (AT_ONCE, 0xF << 20), (AT_ONCE, 0)] {
        for (above, stored) in [
            (8, true),
            (0x10, true),
            (0x18, true),
            (0x20, false),
            (0x28, false),
        ] {
            let m = svc(&[], handler(HARD_FAULT), |s| {
                with(fpccr)(s);
                s.fp.set_cpacr(cpacr);
                s.limits.set_msplim(frame + above);
            });
            let what = format!("{fpccr:x} {cpacr:x} {above:x}");
            let [ret, xpsr] = if stored { [CODE + 2, T] } else { [0, 0] };
            assert_eq!(m.frame(frame), [0, 0, 0, 0, 0, 0, ret, xpsr], "{what}");
            assert_eq!(saved(&m, frame + 0x20), [0; 17], "{what}");
            let s = m.state();
            assert_eq!(
                (s.cfsr, s.hfsr, s.sp),
                (STKOF, FORCED, frame + above),
                "{what}"
            );
            assert_eq!(s.lr, FP_MSP, "{what}");
        }
    }
}

/// The entry whose vector faults, and `HardFault`'s too, locks the core up in `HardFault`, activated with FPCA 0 [§E2.1.16
/// p.1932-1933], by both ways of the FP words.
#[test]
fn an_entry_that_locks_up_ends_the_context() {
    for fpccr in [ENABLED, AT_ONCE] {
        let (m, end) = everywhere(|| {
            built(&[SVC], &[], |s| {
                with(fpccr)(s);
                s.vtor = NOWHERE;
            })
        });
        let stop = Stop::Lockup;
        assert_eq!(end, CoreState::Stopped { stop, pc: LOCKUP });
        let s = m.state();
        assert_eq!((s.ipsr, s.control, s.lr), (HARD_FAULT, 0, FP_MSP));
    }
}

/// SP as the code before the SVC leaves it, also where the block runs again: three times SUB sp, #0x20; SVC; SUBS r2, #1;
/// BNE to the SUB, the handler a BX LR.
#[test]
fn an_entry_reserves_its_frame_below_the_sp_of_the_same_block() {
    let m = halts(
        everywhere(|| {
            let code = [0xB088, SVC, 0x3A01, 0xD1FB, BKPT];
            built(&code, &[(SV_CALL, &[BX_LR])], |s| {
                with(ENABLED)(s);
                s.r[2] = 3;
            })
        }),
        CODE + 8,
    );
    let s = m.state();
    assert_eq!((s.sp, s.fp.fpcar()), (MSP - 0x60, WORDS - 0x60));
}

// ---- what an entry reserves ----

/// A store of the basic words that faults doesn't skip `UpdateFPCCR`. The `HardFault` handler's VMOV then starts the
/// save, whose LSPERR `HardFault` could take when the frame was reserved but not now: it pends, and the VMOV runs.
#[test]
fn an_entry_whose_frame_faults_reserves_the_words() {
    let handler_code = [&VMOV[..], &[BKPT]].concat();
    let m = svc(
        &[(HARD_FAULT, &handler_code)],
        handler(HARD_FAULT) + 4,
        |s| {
            context(s);
            s.sp = END + 0x50;
        },
    );
    let s = m.state();
    assert_eq!((s.cfsr, s.hfsr), (STKERR | LSPERR, FORCED));
    assert_eq!((s.sp, s.lr, s.fp.fpcar()), (END - 0x18, FP_MSP, END + 8));
    assert_eq!(s.fp.fpccr(), ENABLED | THREAD | HFRDY);
    assert_eq!(s.pending, 1 << HARD_FAULT | 1 << SV_CALL);
    assert_eq!(s.fp.s()[1], TWO);
}

/// FPCCR's *RDY bits, each by its fault's enable and its priority against the execution priority of the interrupted
/// code (lines 28-52): from a thread, whose priority is 256, each enabled one; from `SVCall` at 0x40, with `PendSV` at
/// 0x10 taken, the enabled ones above 0x40, here also below BASEPRI's 0x30. HFRDY is always 1; the thread's privilege
/// and mode are USER and THREAD.
#[test]
fn an_entry_records_which_faults_the_code_could_take() {
    let all = MEMFAULTENA | BUSFAULTENA | USGFAULTENA;
    for (shcsr, control, record) in [
        (0, 0, THREAD),
        (MEMFAULTENA, 0, THREAD | MMRDY),
        (BUSFAULTENA, NPRIV, THREAD | BFRDY | USER),
        (USGFAULTENA, 0, THREAD | UFRDY),
        (all, 0, THREAD | MMRDY | BFRDY | UFRDY),
    ] {
        let m = svc(&[], handler(SV_CALL), |s| {
            context(s);
            s.control |= control;
            (s.shcsr, s.shpr[0]) = (shcsr, 0xF0_F0F0);
        });
        let expected = ENABLED | LSPACT | HFRDY | record;
        assert_eq!(m.state().fp.fpccr(), expected, "{shcsr:x}");
        assert_eq!(m.state().fp.fpcar(), WORDS);
    }
    for (priorities, basepri, record) in [
        (0x80_4020, 0, MMRDY),
        (0x30_3F40, 0, BFRDY | UFRDY),
        (0x20_3040, 0x30, UFRDY),
        (0x20_3040, 0, BFRDY | UFRDY),
    ] {
        let m = halts(
            everywhere(|| {
                built(&[BKPT], &[], |s| {
                    context(s);
                    (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL);
                    (s.shcsr, s.shpr[0]) = (all, priorities);
                    (s.shpr[1], s.shpr[2]) = (0x40 << 24, 0x10 << 16);
                    (s.basepri, s.pending) = (basepri, 1 << PEND_SV);
                })
            }),
            handler(PEND_SV),
        );
        let expected = ENABLED | LSPACT | HFRDY | record;
        assert_eq!(m.state().fp.fpccr(), expected, "{priorities:x}");
        assert_eq!(m.state().lr, FP_HANDLER);
    }
}

/// An entry from Handler mode with CONTROL.SPSEL 1, as a return to it with `EXC_RETURN`.SPSEL 1 leaves it: the main stack
/// is active, so SPLIMVIOL goes by its limit, not by the process stack's (lines 9-14).
#[test]
fn an_entry_from_handler_mode_goes_by_the_main_stack_s_limit() {
    let m = halts(
        everywhere(|| {
            built(&[UDF], &[], |s| {
                context(s);
                (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL);
                s.control |= SPSEL;
                s.limits.set_psplim(MSP);
            })
        }),
        handler(HARD_FAULT),
    );
    assert_eq!(m.state().fp.fpccr(), ENABLED | LSPACT | HFRDY);
}

/// An entry with FPCA 1 and LSPACT 1, which only software brings together: with LSPEN 1 it records its own frame over
/// the earlier one; with LSPEN 0 it stores the registers, and FPCCR and FPCAR stay.
#[test]
fn an_entry_over_a_context_not_saved_yet() {
    let old = LSPACT | USER | MMRDY | BFRDY | UFRDY | SPLIMVIOL;
    for (fpccr, after, at, stored) in [
        (ENABLED, LSPACT | THREAD | HFRDY, WORDS, [0; 17]),
        (AT_ONCE, old, RAM + 0x100, frame_words()),
    ] {
        let m = svc(&[], handler(SV_CALL), |s| {
            with(fpccr | old)(s);
            s.fp.set_fpcar(RAM + 0x100);
        });
        let s = m.state();
        assert_eq!((s.fp.fpccr(), s.fp.fpcar()), (fpccr | after, at));
        assert_eq!(saved(&m, WORDS), stored, "{fpccr:x}");
        assert_eq!(saved(&m, RAM + 0x100), [0; 17], "{fpccr:x}");
    }
}

/// An entry from an IT block: CMP; ITT EQ; SVC; MOVS r4, #7. The frame holds the ITSTATE of the MOVS, 0x08, bits 7:2 at
/// 15:10, and the return goes on with it, by both ways of the FP words.
#[test]
fn an_entry_from_an_it_block_keeps_itstate() {
    let handler_code = [&VMOV[..], &[BX_LR]].concat();
    for (fpccr, entry, save) in [(ENABLED, 12, 17), (AT_ONCE, 40, 0)] {
        let m = halts(
            everywhere(|| {
                let code = [0x4280, 0xBF04, SVC, MOVS_R4_7, BKPT];
                built(&code, &[(SV_CALL, &handler_code)], with(fpccr))
            }),
            CODE + 8,
        );
        assert_eq!(m.state().r[4], 7);
        let retpsr = 0x6000_0800 | T;
        assert_eq!(m.frame(MSP - 0x68)[6..], [CODE + 6, retpsr]);
        assert_eq!(saved(&m, WORDS), frame_words());
        assert_eq!(m.cycles, 2 + 3 + entry + save + 1 + 3 + 35 + 1 + 3);
    }
}

// ---- CLRONRET ----

/// CLRONRET 1 clears S0 to S15 and FPSCR of a handler with a context, FPCA 1, at its return with a basic frame (lines
/// 29-42); without one, or with CLRONRET 0, they stay. The return leaves FPCA 0. No check of CP10 is made: with CPACR 0
/// too, the choice of the simulator, the pseudocode's on Armv8.0-M (line 36).
#[test]
fn clronret_clears_the_handler_s_context() {
    let off = |s: &mut Armv8mState| s.fp.set_cpacr(0);
    let nothing = |_: &mut Armv8mState| {};
    let cases: [(u32, u32, Setup, bool); 4] = [
        (CLRONRET, FPCA, nothing, true),
        (CLRONRET, FPCA, off, true),
        (CLRONRET, 0, nothing, false),
        (0, FPCA, nothing, false),
    ];
    for (clears, control, setup, zero) in cases {
        for lr in [super::THREAD_MSP, super::THREAD_PSP] {
            let m = returned(lr, |s| {
                s.fp.set_fpccr(ENABLED | clears);
                s.control = control;
                setup(s);
            });
            let s = m.state();
            let expected = if zero {
                (cleared(), 0)
            } else {
                (words(), FPSCR)
            };
            assert_eq!((s.fp.s(), s.fp.fpscr()), expected, "{clears:x} {control}");
            assert_eq!(s.control, lr >> 1 & SPSEL, "{clears:x} {control}");
        }
    }
}

/// `SVCall`'s return by BX LR to `lr`, whose frame on either stack goes to a BKPT, from the thread's context and what
/// `setup` leaves.
fn returned(lr: u32, setup: impl Fn(&mut Armv8mState)) -> Machine {
    halts(
        everywhere(|| {
            returning(lr, |s| {
                (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL);
                setup(s);
            })
        }),
        CODE + 2,
    )
}

/// BX LR, the frame's return address, a BKPT, behind it: LR `lr`, each stack at a frame of T and, for Handler mode,
/// `PendSV`; the thread's context in the registers, CONTROL 0, and what `setup` leaves.
fn returning(lr: u32, setup: impl Fn(&mut Armv8mState)) -> Machine {
    let mut m = built(&[BX_LR, BKPT], &[], |s| {
        context(s);
        (s.control, s.lr) = (0, lr);
        (s.sp, s.other_sp) = (MSP - 0x68, PSP - 0x68);
        setup(s);
    });
    let ipsr = if lr & 8 == 0 { PEND_SV } else { 0 };
    for sp in [MSP - 0x68, PSP - 0x68] {
        m.set_word(sp + 0x18, CODE + 2);
        m.set_word(sp + 0x1C, T | ipsr);
        for (k, word) in (0..).zip(stacked()) {
            m.set_word(sp + 0x20 + 4 * k, word);
        }
    }
    m
}

/// The FP words of [`returning`]'s frame, FPSCR's all ones.
fn stacked() -> [u32; 17] {
    core::array::from_fn(|k| {
        if k < 16 {
            0xC000 + u32::try_from(k).expect("small")
        } else {
            u32::MAX
        }
    })
}

/// S0 to S15 and FPSCR once loaded from it, FPSCR's reserved bits 0 [§D1.2.103].
fn loaded() -> [u32; 17] {
    let mut words = stacked();
    words[16] = 0xF7C0_009F;
    words
}

/// S0 to S15 and FPSCR.
fn first_words(s: &Armv8mState) -> [u32; 17] {
    core::array::from_fn(|k| if k < 16 { s.fp.s()[k] } else { s.fp.fpscr() })
}

/// CLRONRET before a return with an FP frame: the frame's context is loaded over the zeros; with LSPACT 1, which ends
/// there, nothing is loaded, and the zeros stay, the pseudocode's outcome.
#[test]
fn clronret_comes_before_the_frame_s_context() {
    for (act, expected) in [(0, loaded()), (LSPACT, [0; 17])] {
        let m = returned(FP_MSP, |s| {
            s.fp.set_fpccr(ENABLED | CLRONRET | act);
            s.control = FPCA;
        });
        let s = m.state();
        assert_eq!(first_words(s), expected, "{act}");
        assert_eq!(s.fp.s()[16..], words()[16..], "{act}");
        assert_eq!((s.control, s.sp), (FPCA, MSP), "{act}");
        assert_eq!(s.fp.fpccr(), ENABLED | CLRONRET, "{act}");
    }
}

/// CLRONRET before a tail chain, of a system exception and of an interrupt that return: `PendSV`'s handler finds the
/// registers cleared, and no context.
#[test]
fn clronret_clears_before_a_tail_chain() {
    let irq = 16 + 5;
    for interrupt in [false, true] {
        let m = halts(
            everywhere(|| {
                let mut m = with_interrupts(&[BX_LR], &[]);
                let s = m.state_mut();
                context(s);
                s.fp.set_fpccr(ENABLED | CLRONRET);
                (s.lr, s.pending) = (super::THREAD_MSP, 1 << PEND_SV);
                if interrupt {
                    s.ipsr = irq;
                    s.activate_interrupts(0, 1 << 5);
                } else {
                    (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL);
                }
                m
            }),
            handler(PEND_SV),
        );
        let s = m.state();
        assert_eq!((s.fp.s(), s.fp.fpscr()), (cleared(), 0), "{interrupt}");
        assert_eq!((s.control, s.lr), (0, super::THREAD_MSP), "{interrupt}");
    }
}

/// Where the returning exception isn't active, `ValidateExceptionReturn` raises INVPC before CLRONRET (lines 7-9): the
/// registers stay.
#[test]
fn clronret_clears_nothing_where_the_exception_is_not_active() {
    let m = halts(
        everywhere(|| {
            returning(super::THREAD_MSP, |s| {
                s.fp.set_fpccr(ENABLED | CLRONRET);
                (s.ipsr, s.control) = (SV_CALL, FPCA);
            })
        }),
        handler(HARD_FAULT),
    );
    let s = m.state();
    assert_eq!((s.cfsr, s.fp.s(), s.fp.fpscr()), (INVPC, words(), FPSCR));
}

// ---- the return ----

/// A return of an FP frame to each mode and stack: S0 to S15 and FPSCR from it, FPCA 1, SP behind the frame's 0x68
/// bytes. CP10's check is of the mode returned to: Handler mode is privileged, nPRIV 1 or not.
fn loads_the_context(fast: bool) {
    for (lr, control, end) in [
        (FP_MSP, 0, (MSP, PSP - 0x68)),
        (FP_PSP, SPSEL, (PSP, MSP - 0x68)),
        (FP_HANDLER, NPRIV, (MSP, PSP - 0x68)),
    ] {
        let build = || {
            let m = returning(lr, |s| {
                (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL | 1 << PEND_SV);
                s.fp.set_cpacr(PRIVILEGED);
                s.control = control & NPRIV;
            });
            if fast { m } else { slow(m) }
        };
        let m = halts(everywhere(build), CODE + 2);
        let s = m.state();
        assert_eq!(first_words(s), loaded(), "{lr:x}");
        assert_eq!(s.fp.s()[16..], words()[16..], "{lr:x}");
        assert_eq!((s.sp, s.other_sp), end, "{lr:x}");
        assert_eq!(s.control, control | FPCA, "{lr:x}");
        assert_eq!(m.cycles, 3 + 35 + 3, "{lr:x}");
    }
}

/// The words loaded in place.
#[test]
fn a_return_loads_the_context_of_an_fp_frame() {
    loads_the_context(true);
}

/// The words loaded by the engine's access.
#[test]
fn a_return_loads_the_context_of_an_fp_frame_by_the_engine_s_access() {
    loads_the_context(false);
}

/// The faults of a return with an FP frame, each escalated and tail-chained with the frame left on its stack, `FType`
/// 0: INVPC of a frame for the other mode, which leaves LSPACT and the registers; UNSTKERR of a basic word, with LSPACT
/// 1 too, which stays; NOCP of an unprivileged thread, on the process stack.
#[test]
fn a_return_s_fault_leaves_the_fp_frame() {
    let cases: [(u32, u32, u32, Setup); 3] = [
        (INVPC, LSPACT, PEND_SV, |_| {}),
        (UNSTKERR, LSPACT, 0, |s| s.other_sp = NOWHERE),
        (NOCP, 0, 0, |s| {
            s.fp.set_cpacr(PRIVILEGED);
            s.control = NPRIV;
        }),
    ];
    for (cause, act, ipsr, setup) in cases {
        let build = || {
            let mut m = returning(FP_PSP, |s| {
                (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL);
                s.fp.set_fpccr(ENABLED | act);
                setup(s);
            });
            m.set_word(PSP - 0x68 + 0x1C, T | ipsr);
            m
        };
        let frame = build().state().other_sp;
        let m = halts(everywhere(build), handler(HARD_FAULT));
        let s = m.state();
        assert_eq!((s.cfsr, s.hfsr), (cause, FORCED));
        assert_eq!((s.lr, s.sp, s.other_sp), (FP_PSP, MSP - 0x68, frame));
        assert_eq!((s.fp.s(), s.fp.fpccr()), (words(), ENABLED | act));
        assert_eq!(s.control & FPCA, 0);
        assert_eq!(m.cycles, 3 + 10 + 12 + 3);
    }
}

/// A return whose fault can't escalate from FAULTMASK locks the core up, the frame consumed, 0x68 or 0x20 bytes, and
/// FPCA NOT `FType` [§E2.1.196 p.2012 lines 51-60], from FPCA 1 and 0: by INVPC, UNSTKERR, and, with an FP frame, NOCP.
/// The next FP instruction would run the check again.
#[test]
fn a_return_that_locks_up_leaves_fpca_by_the_frame() {
    let inactive: Setup = |s| s.active = 1 << HARD_FAULT;
    let nowhere: Setup = |s| s.sp = NOWHERE;
    let refused: Setup = |s| s.fp.set_cpacr(0);
    let (fp, basic) = ((FP_MSP, FPCA), (super::THREAD_MSP, 0));
    for ((lr, fpca), cause, end, setup) in [
        (fp, INVPC, MSP, inactive),
        (fp, UNSTKERR, NOWHERE + 0x68, nowhere),
        (fp, NOCP, MSP, refused),
        (basic, INVPC, MSP - 0x48, inactive),
        (basic, UNSTKERR, NOWHERE + 0x20, nowhere),
    ] {
        for control in [0, FPCA] {
            let masked = |s: &mut Armv8mState| {
                (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL | 1 << HARD_FAULT);
                (s.faultmask, s.control) = (1, control);
                setup(s);
            };
            let (m, stopped) = everywhere(|| returning(lr, masked));
            let stop = Stop::Lockup;
            assert_eq!(stopped, CoreState::Stopped { stop, pc: LOCKUP });
            let s = m.state();
            assert_eq!((s.cfsr, s.hfsr, s.ipsr), (cause, 0, 0), "{lr:x}");
            assert_eq!((s.sp, s.control), (end, fpca), "{lr:x} {cause:x}");
        }
    }
}

/// On a core without an FPU `FType` 0, which is UNPREDICTABLE there, is ignored: a return pops the basic frame, a tail
/// chain's LR has `FType` 1 [§E2.1.400 p.2079 lines 8-9], and a lockup consumes 0x20 bytes, FPCA 0.
#[test]
fn a_core_without_an_fpu_ignores_ftype() {
    let build = |setup: fn(&mut Armv8mState)| {
        move || {
            let mut m = machine(&[BX_LR, BKPT], &[]);
            m.set_word(MSP - 0x20 + 0x18, CODE + 2);
            m.set_word(MSP - 0x20 + 0x1C, T);
            let s = m.state_mut();
            (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL);
            (s.sp, s.lr) = (MSP - 0x20, FP_MSP);
            setup(s);
            m
        }
    };
    let m = halts(everywhere(build(|_| {})), CODE + 2);
    assert_eq!((m.state().sp, m.state().control), (MSP, 0));
    assert_eq!(m.cycles, 3 + 10 + 3);
    let pends = build(|s| s.pending = 1 << PEND_SV);
    let m = halts(everywhere(pends), handler(PEND_SV));
    assert_eq!(
        (m.state().lr, m.state().sp),
        (super::THREAD_MSP, MSP - 0x20)
    );
    let (m, _) = everywhere(build(|s| {
        (s.active, s.faultmask) = (1 << HARD_FAULT, 1);
    }));
    let s = m.state();
    assert_eq!((s.pc, s.sp, s.control), (LOCKUP, MSP, 0));
}

/// The bits of an `EXC_RETURN` value that the core ignores, ES, which BX drops, and bit 1, set: a return loads the context of the frame
/// that `FType` names; a tail chain keeps `FType`, SPSEL, and bit 1, and clears ES [§E2.1.400 p.2079, §E2.1.122 p.1973
/// lines 29-36]; and a lockup consumes the frame, of a return to Thread and to Handler mode.
#[test]
fn a_return_ignores_the_reserved_bits_of_its_value() {
    let m = returned(FP_PSP | 3, |_| {});
    let s = m.state();
    assert_eq!(
        (first_words(s), s.sp, s.control),
        (loaded(), PSP, SPSEL | FPCA)
    );
    let m = halts(
        everywhere(|| {
            returning(FP_PSP | 3, |s| {
                (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL);
                s.pending = 1 << PEND_SV;
            })
        }),
        handler(PEND_SV),
    );
    assert_eq!((m.state().lr, m.state().sp), (FP_PSP | 2, MSP - 0x68));
    for (lr, ipsr) in [
        (FP_MSP | 3, 0),
        (FP_MSP | 7, 0),
        (FP_HANDLER, HARD_FAULT),
        (FP_HANDLER | 3, HARD_FAULT),
    ] {
        let (m, stopped) = everywhere(|| {
            returning(lr, |s| {
                (s.ipsr, s.active, s.faultmask) = (SV_CALL, 1 << HARD_FAULT, 1);
            })
        });
        let stop = Stop::Lockup;
        assert_eq!(stopped, CoreState::Stopped { stop, pc: LOCKUP }, "{lr:x}");
        let s = m.state();
        let sp = if lr & 4 == 0 { MSP } else { PSP };
        assert_eq!((s.cfsr, s.ipsr, s.sp), (INVPC, ipsr, sp), "{lr:x}");
        assert_eq!(s.control & FPCA, FPCA, "{lr:x}");
    }
}

/// S0 to S31 whose every byte has a value of its own, so that a byte left out or at another place shows.
fn every_byte() -> [u32; 32] {
    core::array::from_fn(|k| {
        let first = 1 + 4 * u8::try_from(k).expect("small");
        u32::from_le_bytes([0, 1, 2, 3].map(|n| first + n))
    })
}

/// SVC from a thread whose S registers are [`every_byte`]'s, FPCCR `fpccr`, over words of ones, with the fast path or
/// without. The handler: VLDMIA r1, {s0-s15}; BX LR.
fn over_ones(fpccr: u32, fast: bool) -> Machine {
    let handler_code = [0xEC91, 0x0A10, BX_LR];
    let mut m = built(&[SVC, BKPT], &[(SV_CALL, &handler_code)], |s| {
        with(fpccr)(s);
        s.fp.set_s(every_byte());
        s.r[1] = RAM;
    });
    for k in 0..17 {
        m.set_word(WORDS + 4 * index(k), u32::MAX);
    }
    if fast { m } else { slow(m) }
}

/// The entry's store or the lazy save, and the return's load, move every byte, in place and by the engine's access. One run
/// each, since the tests above cut the same programs.
#[test]
fn every_byte_of_the_context_moves() {
    for (fpccr, fast) in [
        (ENABLED, true),
        (ENABLED, false),
        (AT_ONCE, true),
        (AT_ONCE, false),
    ] {
        let mut m = over_ones(fpccr, fast);
        assert_eq!(m.halt(), CODE + 2);
        let stored = saved(&m, WORDS);
        assert_eq!(stored[..16], every_byte()[..16], "{fpccr:x} {fast}");
        assert_eq!(m.state().fp.s(), every_byte(), "{fpccr:x} {fast}");
    }
}

/// CLRONRET clears every byte of S0 to S15, and none of S16.
#[test]
fn clronret_clears_every_byte() {
    let m = returned(super::THREAD_MSP, |s| {
        s.fp.set_fpccr(ENABLED | CLRONRET);
        s.control = FPCA;
        s.fp.set_s([u32::MAX; 32]);
    });
    let expected = core::array::from_fn(|k| if k < 16 { 0 } else { u32::MAX });
    assert_eq!(m.state().fp.s(), expected);
}

// ---- the System Control Space ----

/// `SVCall`'s return by BX LR to the process stack, whose FP frame is at `frame` in the RAM below the System Control
/// Space, FPCCR `fpccr`: its end in the state and the cycles, whole and cut at every cycle, with the fast path or
/// without, which end alike.
fn below_the_space(frame: u32, fpccr: u32, setup: impl Fn(&mut Armv8mState)) -> (Armv8mState, u64) {
    let run = |fast, step| {
        let mut core = below_scs::returning(frame);
        let arch = core.arch().clone().with_fpu(Fpu::FPV5_SINGLE);
        *core.arch_mut() = arch;
        let own = core.bus_mut().view_mut(BELOW).expect("the RAM has a view");
        let at = (frame - BELOW) as usize + 0x20;
        let bytes = stacked().map(u32::to_le_bytes).concat();
        for (byte, value) in own[at..].iter_mut().zip(bytes) {
            *byte = value;
        }
        let s = core.arch_mut().state_mut();
        context(s);
        s.fp.set_fpccr(fpccr);
        (s.control, s.lr) = (0, FP_PSP);
        setup(s);
        below_scs::run_to_halt(&mut core, fast, step)
    };
    let whole = run(true, 1_000);
    for (fast, step) in [(true, 1), (false, 1_000), (false, 1)] {
        assert_eq!(run(fast, step), whole, "{frame:#x} {fast} {step}");
    }
    whole
}

/// The FP frame whose FPSCR is the last word below the space is loaded, and one 4 bytes higher, whose FPSCR would be
/// the space's first word, is refused before an FP word is loaded, as a basic frame is: UNSTKERR [§B8.2 p.267, RRJHJ].
/// With LSPACT 1 no FP word is loaded, so nothing is refused.
#[test]
fn an_fp_frame_into_the_space_is_refused() {
    let last = BELOW + BELOW_SIZE - 0x64;
    let (s, cycles) = below_the_space(last, ENABLED, |_| {});
    assert_eq!((s.pc, s.cfsr, s.sp), (CODE + 2, 0, last + 0x68));
    assert_eq!((first_words(&s), cycles), (loaded(), 3 + 35 + 3));
    let (s, _) = below_the_space(last + 4, ENABLED, |_| {});
    assert_eq!((s.pc, s.cfsr), (handler(BUS_FAULT), UNSTKERR));
    assert_eq!((s.fp.s(), s.other_sp), (words(), last + 4));
    let (s, cycles) = below_the_space(last + 4, ENABLED | LSPACT, |_| {});
    assert_eq!((s.pc, s.cfsr, s.sp), (CODE + 2, 0, last + 4 + 0x68));
    assert_eq!((s.fp.s(), cycles), (words(), 3 + 10 + 3));
}

/// An entry that stores the context into the space, `PendSV`'s from Thread mode on the process stack: the store of the
/// frame's word there is refused, STKERR, whose `BusFault` beats `PendSV` by its number.
#[test]
fn an_fp_frame_stored_into_the_space_is_stkerr() {
    let frame = BELOW + BELOW_SIZE - 0x60;
    let (s, _) = below_the_space(frame, AT_ONCE, |s| {
        (s.ipsr, s.active, s.pending) = (0, 0, 1 << PEND_SV);
        (s.control, s.sp, s.other_sp) = (SPSEL | FPCA, frame + 0x68, MSP);
    });
    assert_eq!((s.pc, s.cfsr), (handler(BUS_FAULT), STKERR));
    assert_eq!((s.other_sp, s.lr), (frame, FP_PSP));
}

// ---- contexts that a handler keeps ----

/// Two threads on process stacks, each with S0 to S31 and FPSCR of its own, that yield through `PendSV`, whose handler
/// saves S16 to S31, R4 to R11, and LR on the thread's stack and switches the stacks: each finds its own values again.
/// Lazily and at once, whole and cut at every cycle. The handler reads the saved PSP of the other thread at `OTHER` and
/// leaves the thread's there.
#[test]
fn two_threads_keep_their_contexts_across_a_switch() {
    const OTHER: u32 = RAM + 0x3000;
    // VLDMIA r4, {s0-s31}; VMSR FPSCR, r8; STR r6, [r7]; NOP; VMRS r9, FPSCR; VSTMIA r5, {s0-s31}; STR r9, [r5, #128];
    // STR r6, [r7]; NOP; BKPT.
    let thread = [
        0xEC94, 0x0A20, 0xEEE1, 0x8A10, 0x603E, 0xBF00, 0xEEF1, 0x9A10, 0xEC85, 0x0A20, 0xF8C5,
        0x9080, 0x603E, 0xBF00, BKPT,
    ];
    // MRS r0, PSP; VSTMDB r0!, {s16-s31}; STMDB r0!, {r4-r11, lr}; MOVW and MOVT r1, OTHER; LDR r2, [r1]; STR r0, [r1];
    // MOV r0, r2; LDMIA r0!, {r4-r11, lr}; VLDMIA r0!, {s16-s31}; MSR PSP, r0; BX LR.
    let switch = [
        0xF3EF, 0x8009, 0xED20, 0x8A10, 0xE920, 0x4FF0, 0xF243, 0x0100, 0xF2C2, 0x0100, 0x680A,
        0x6008, 0x4610, 0xE8B0, 0x4FF0, 0xECB0, 0x8A10, 0xF380, 0x8809, BX_LR,
    ];
    // Of thread `k`: what it loads, where it stores, and its FPSCR.
    let (from, to) = (|k: u32| RAM + 0x100 * k, |k: u32| RAM + 0x1000 + 0x100 * k);
    let value = |k: u32, n: u32| 0xA0_0000 + 0x1000 * k + n;
    let fpscr = |k: u32| (k + 1) << 28;
    let registers = |k: u32| [from(k), to(k), PENDSVSET, ICSR, fpscr(k)];
    for fpccr in [ENABLED, AT_ONCE] {
        let build = || {
            let mut m = built(&thread, &[(PEND_SV, &switch)], |s| {
                on(s);
                s.fp.set_fpccr(fpccr);
                (s.control, s.sp, s.other_sp) = (SPSEL, PSP, MSP);
                s.r[4..9].copy_from_slice(&registers(0));
            });
            for (k, n) in (0..2).flat_map(|k| (0..32).map(move |n| (k, n))) {
                m.set_word(from(k) + 4 * n, value(k, n));
            }
            // The other thread, as the handler left it: R4 to R11, LR, S16 to S31, and a basic frame at its start.
            let saved = PSP - 0x800;
            m.set_word(OTHER, saved);
            for (n, value) in (0..).zip(registers(1)) {
                m.set_word(saved + 4 * n, value);
            }
            m.set_word(saved + 0x20, super::THREAD_PSP);
            m.set_word(saved + 0x64 + 0x18, CODE);
            m.set_word(saved + 0x64 + 0x1C, T);
            m
        };
        // The first thread halts once both have stored.
        let (m, pc) = halted(build);
        assert_eq!(pc, CODE + 28, "{fpccr:x}");
        for k in 0..2 {
            for n in 0..32 {
                assert_eq!(m.word(to(k) + 4 * n), value(k, n), "{fpccr:x} {k} {n}");
            }
            assert_eq!(m.word(to(k) + 0x80), fpscr(k), "{fpccr:x} {k}");
        }
        assert_eq!((m.state().r[5], m.state().sp), (to(0), PSP));
    }
}

/// The exception number of interrupt 40.
const IRQ: u32 = 16 + 40;

/// A thread's FP code at its halt, by runs of `step` cycles at most, interrupt 40 pended after `at` of them, from FPCCR
/// `fpccr`: the thread loads S0 to S31 from the RAM's start and FPSCR from r8 and stores them at `RAM + 0x200` and in
/// r9; the handler writes S0, S1, S15, and FPSCR.
fn interrupted(fpccr: u32, at: u64, step: u64) -> Machine {
    // VLDMIA r4, {s0-s31}; VMSR FPSCR, r8; NOP; NOP; VMRS r9, FPSCR; VSTMIA r5, {s0-s31}; BKPT.
    let code = [
        0xEC94, 0x0A20, 0xEEE1, 0x8A10, 0xBF00, 0xBF00, 0xEEF1, 0x9A10, 0xEC85, 0x0A20, BKPT,
    ];
    // VMOV.F32 s0, s1, and s15, #2.0; VMSR FPSCR, r0; BX LR.
    let isr = [
        0xEEB0, 0x0A00, 0xEEF0, 0x0A00, 0xEEF0, 0x7A00, 0xEEE1, 0x0A10, BX_LR,
    ];
    let mut m = with_interrupts(&code, &[(IRQ, &isr)]);
    for n in 0..32 {
        m.set_word(RAM + 4 * n, 0xD000 + n);
    }
    let s = m.state_mut();
    on(s);
    s.fp.set_fpccr(fpccr);
    s.enable_interrupts(1, 1 << 8);
    (s.r[4], s.r[5], s.r[8]) = (RAM, RAM + 0x200, 0x6000_0000);
    while m.cycles < at {
        assert_eq!(m.run(1), CoreState::Running);
    }
    m.core.arch_mut().input(40, sim::Moved::Pulsed);
    let mut end = CoreState::Running;
    while end == CoreState::Running {
        assert!(m.cycles < 1_000, "a halt");
        end = m.run(step);
    }
    let halt = CoreState::Stopped {
        stop: Stop::Halted,
        pc: CODE + 20,
    };
    assert_eq!(end, halt, "{fpccr:x} {at}");
    m
}

/// The board's core with the FPU.
fn with_interrupts(code: &[u16], handlers: &[(u32, &[u16])]) -> Machine {
    let mut m = board(code, handlers);
    let arch = m.core.arch().clone().with_fpu(Fpu::FPV5_SINGLE);
    *m.core.arch_mut() = arch;
    m
}

/// An interrupt at every cycle of a thread's FP code: the thread's S0 to S31 and FPSCR are its own at the end, lazily
/// and at once.
#[test]
fn an_interrupt_keeps_the_context_it_interrupts() {
    let mut lazily = 0;
    for (fpccr, at) in [ENABLED, AT_ONCE]
        .into_iter()
        .flat_map(|f| (0..7).map(move |at| (f, at)))
    {
        let m = interrupted(fpccr, at, 10_000);
        let kept: [u32; 32] = core::array::from_fn(|n| m.word(RAM + 0x200 + 4 * index(n)));
        assert_eq!(kept, core::array::from_fn(|n| 0xD000 + index(n)));
        assert_eq!(m.state().r[9], 0x6000_0000, "{fpccr:x} {at}");
        let cut = interrupted(fpccr, at, 1);
        assert_eq!((cut.state(), cut.cycles), (m.state(), m.cycles));
        lazily += u32::from(m.state().fp.fpccr() & THREAD != 0);
    }
    // Every interrupt but the one before the first FP instruction found a context.
    assert_eq!(lazily, 6, "the entries that reserved an FP frame");
}

/// `n` as a word's index.
fn index(n: usize) -> u32 {
    u32::try_from(n).expect("small")
}
