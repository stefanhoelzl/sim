//! The author's tests of the stack limits (specs/planned/exceptions/derived-exceptions.md at 53b89502d, "Tests that
//! decide done"): STKOF of each SP-writing form with SP unchanged and no access below the limit, none for MSR, none for
//! LDR into SP, a limit raised above SP faulting at the next write, and the limit of the stack the mode and
//! CONTROL.SPSEL select. The rules are `RSPCheck` and `_SP` [DDI0553 rB.z §E2.1.356 p.2067, §E2.1.12 p.1931-1932],
//! `LookUpSPLim` [§E2.1.278 p.2036], `ViolatesSPLim` [§E2.1.432 p.2093], and the board's answers
//! (specs/hardware/cortex-m33/ref/registers-and-modes.md section 7). A STKOF from reset escalates to `HardFault`,
//! FORCED [§E2.1.78 p.1949-1950].

use super::{BKPT, CODE, FORCED, HARD_FAULT, MSP, PSP, T, handler, machine};

/// UFSR's STKOF, CFSR bit 20 [DDI0553 rB.z §D1.2.270 p.1897-1899].
const STKOF: u32 = 1 << 20;

/// The limit of the decrementing forms: their frame from MSP fits above it, their new SP doesn't.
const LIMIT: u32 = MSP - 0x20;

/// The forms that write SP below it from MSP, each its halfwords and R0: PUSH {r0-r7, lr} (T1), STMDB sp!, {r0-r8} (T1),
/// SUB sp, #0x100 (T1), MOV sp, r0 (T1), ADD sp, r0 (T2) of R0 -0x100, STR r0, \[sp, #-0x24\]! (T4), STRB and STRH of
/// the same, LDR r1, \[sp, #-0x24\]! (T4), LDRB, LDRH, LDRSB, and LDRSH r1 of the same, STRD and LDRD r0, r1, \[sp,
/// #-0x28\]! (T1), LDMDB sp!, {r0-r8} (T1) [§C2.4].
const DECREMENTS: [(&[u16], u32); 15] = [
    (&[0xB5FF], 0x10),
    (&[0xE92D, 0x01FF], 0x10),
    (&[0xB0C0], 0x10),
    (&[0x4685], MSP - 0x100),
    (&[0x4485], 0x100_u32.wrapping_neg()),
    (&[0xF84D, 0x0D24], 0x10),
    (&[0xF80D, 0x0D24], 0x10),
    (&[0xF82D, 0x0D24], 0x10),
    (&[0xF85D, 0x1D24], 0x10),
    (&[0xF81D, 0x1D24], 0x10),
    (&[0xF83D, 0x1D24], 0x10),
    (&[0xF91D, 0x1D24], 0x10),
    (&[0xF93D, 0x1D24], 0x10),
    (&[0xE96D, 0x010A], 0x10),
    (&[0xE97D, 0x010A], 0x10),
];

/// The flags before a form that raises STKOF are in its frame, though the instruction behind it would write them all:
/// CMP r0, r0, which sets Z and C; SUB sp, #0x100; CMP r0, #1.
#[test]
fn the_flags_before_a_write_of_sp_below_its_limit_are_in_the_frame() {
    let mut m = machine(&[0x4280, 0xB0C0, 0x2801, BKPT], &[]);
    m.state_mut().limits.set_msplim(LIMIT);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(m.state().cfsr, STKOF);
    assert_eq!(m.frame(LIMIT)[6..], [CODE + 2, 0x6000_0000 | T]);
}

/// Each decrementing form with MSPLIM `LIMIT`: STKOF before any access, SP as it was, so the `HardFault` entry stacks its
/// frame at MSP less 0x20, its return address the instruction's; R1 to R8 as they were, and nothing below the limit
/// written, where the test wrote markers.
#[test]
fn each_form_that_writes_sp_below_its_limit_raises_stkof_with_no_access() {
    for (code, r0) in DECREMENTS {
        let mut code = code.to_vec();
        code.push(BKPT);
        let mut m = machine(&code, &[]);
        for k in 1..=10 {
            m.set_word(LIMIT - 4 * k, 0xAA00 + k);
        }
        let s = m.state_mut();
        for (k, r) in s.r.iter_mut().enumerate().take(9) {
            *r = 0x10 + u32::try_from(k).expect("a register");
        }
        (s.r[0], s.lr) = (r0, 0x0800_0F01);
        s.limits.set_msplim(LIMIT);
        assert_eq!(m.halt(), handler(HARD_FAULT), "{code:04x?}");
        let (_, _, _, cfsr, hfsr) = m.taken();
        assert_eq!((cfsr, hfsr), (STKOF, FORCED), "{code:04x?}");
        assert_eq!(m.state().sp, LIMIT, "{code:04x?}");
        assert_eq!(m.frame(LIMIT)[6..], [CODE, T], "{code:04x?}");
        let regs: Vec<u32> = m.frame(LIMIT)[1..4].to_vec();
        assert_eq!(regs, [0x11, 0x12, 0x13], "{code:04x?}");
        let below: Vec<u32> = (1..=10).map(|k| m.word(LIMIT - 4 * k)).collect();
        let markers: Vec<u32> = (1..=10).map(|k| 0xAA00 + k).collect();
        assert_eq!(below, markers, "{code:04x?}");
    }
}

/// The increments with MSPLIM raised above SP, MSP less 0x40, to MSP [§B3.21 p.116]: ADD sp, #8 (T2) and LDR r0, \[sp\],
/// #4 (T4) check the value written, below the limit; POP {r0-r3} (T1) and LDM sp!, {r0, r1} (T2) check SP before their
/// loads, the board's choice of "SPLIM exception on invalid memory access" [§C2.4.76 p.662 lines 4-18]. STKOF, no
/// register loaded; the entry's frame lies below the limit too, so SP is the limit [§E2.1.12 p.1931 lines 29-30].
#[test]
fn a_limit_raised_above_sp_faults_at_the_next_write() {
    let sp = MSP - 0x40;
    for code in [
        &[0xB002][..],
        &[0xF85D, 0x0B04],
        &[0xBC0F],
        &[0xE8BD, 0x0003],
    ] {
        let mut code = code.to_vec();
        code.push(BKPT);
        let mut m = machine(&code, &[]);
        for k in 0..4 {
            m.set_word(sp + 4 * k, 0xA0 + k);
        }
        let s = m.state_mut();
        (s.r[0], s.r[1], s.r[2], s.r[3]) = (0x10, 0x11, 0x12, 0x13);
        s.sp = sp;
        s.limits.set_msplim(MSP);
        assert_eq!(m.halt(), handler(HARD_FAULT), "{code:04x?}");
        let s = m.state();
        assert_eq!((s.cfsr, s.hfsr, s.sp), (STKOF, FORCED, MSP), "{code:04x?}");
        assert_eq!(s.r[..4], [0x10, 0x11, 0x12, 0x13], "{code:04x?}");
    }
}

/// SP 0x10 below MSPLIM: POP {r0-r3} would leave SP at the limit, which passes, but checks SP before its loads, so it
/// raises STKOF (the board's rows `T3 limit-at-*` of ldm-ldmia-ldmfd.txt); LDR r0, \[sp\], #0x10 checks the value it
/// writes, the limit, and completes (`limit-between-*` of ldrb-immediate.txt and its siblings).
#[test]
fn pop_checks_sp_before_and_ldr_checks_the_value_written() {
    let sp = MSP - 0x10;
    let mut m = machine(&[0xBC0F, BKPT], &[]);
    m.state_mut().sp = sp;
    m.state_mut().limits.set_msplim(MSP);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(m.state().cfsr, STKOF);
    let mut m = machine(&[0xF85D, 0x0B10, BKPT], &[]);
    m.set_word(sp, 0x77);
    m.state_mut().sp = sp;
    m.state_mut().limits.set_msplim(MSP);
    assert_eq!(m.halt(), CODE + 4);
    let s = m.state();
    assert_eq!((s.r[0], s.sp, s.cfsr), (0x77, MSP, 0));
}

/// MSR to MSP doesn't check the limit [§C2.4.126 p.762, `skipLimitCheck`], nor MSR to MSPLIM; LDR into SP doesn't, the
/// board's choice [§B3.21 p.116]: each completes with SP below its limit.
#[test]
fn msr_and_ldr_into_sp_do_not_check_the_limit() {
    let low = MSP - 0x100;
    // MSR MSP, r0 (SYSm 8); LDR sp, [r1] (T3).
    for code in [&[0xF380, 0x8808][..], &[0xF8D1, 0xD000]] {
        let mut code = code.to_vec();
        code.push(BKPT);
        let at = CODE + 2 * u32::try_from(code.len() - 1).expect("a length");
        let mut m = machine(&code, &[]);
        m.set_word(MSP, low);
        let s = m.state_mut();
        (s.r[0], s.r[1]) = (low, MSP);
        s.limits.set_msplim(LIMIT);
        assert_eq!(m.halt(), at, "{code:04x?}");
        assert_eq!((m.state().sp, m.state().cfsr), (low, 0), "{code:04x?}");
    }
    // MSR MSPLIM, r0 (SYSm 0x0A) of MSP + 0x10, above SP: no fault; PUSH {r0} then writes below it.
    let mut m = machine(&[0xF380, 0x880A, 0xB401, BKPT], &[]);
    m.state_mut().r[0] = MSP + 0x10;
    assert_eq!(m.halt(), handler(HARD_FAULT));
    let s = m.state();
    assert_eq!(
        (s.limits.msplim(), s.cfsr, s.sp),
        (MSP + 0x10, STKOF, MSP + 0x10)
    );
}

/// `LookUpSPLim` [§E2.1.278 p.2036]: in Thread mode with CONTROL.SPSEL 1, PSPLIM limits SP, the process stack, and
/// MSPLIM doesn't. PUSH {r0-r7, lr} from PSP with PSPLIM PSP less 0x20 raises STKOF; with only MSPLIM above PSP it
/// completes.
#[test]
fn the_limit_is_the_active_stacks() {
    let mut m = machine(&[0xB5FF, BKPT], &[]);
    let s = m.state_mut();
    (s.control, s.sp, s.other_sp) = (0b10, PSP, MSP);
    s.limits.set_psplim(PSP - 0x20);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    let s = m.state();
    assert_eq!((s.cfsr, s.other_sp, s.sp), (STKOF, PSP - 0x20, MSP));
    let mut m = machine(&[0xB5FF, BKPT], &[]);
    let s = m.state_mut();
    (s.control, s.sp, s.other_sp) = (0b10, PSP, MSP);
    s.limits.set_msplim(MSP);
    assert_eq!(m.halt(), CODE + 2);
    assert_eq!((m.state().sp, m.state().cfsr), (PSP - 0x24, 0));
}

/// The `testing` seam's setters keep the larger of the two limits, which a write of SP compares first, and clear a
/// limit's bits 2:0, RES0 [§D1.2.177 p.1757].
#[test]
fn the_seams_setters_keep_the_larger_limit() {
    let mut m = machine(&[BKPT], &[]);
    let limits = &mut m.state_mut().limits;
    limits.set_msplim(MSP + 7);
    assert_eq!(
        (limits.msplim(), limits.psplim(), limits.larger()),
        (MSP, 0, MSP)
    );
    limits.set_psplim(PSP);
    assert_eq!(limits.larger(), MSP);
    limits.set_msplim(0);
    assert_eq!((limits.msplim(), limits.larger()), (0, PSP));
}

/// Reset sets both limits 0 [§E2.1.402 p.2081 lines 40-42], the larger with them.
#[test]
fn reset_clears_the_limits_and_the_larger() {
    let mut m = machine(&[BKPT], &[]);
    m.state_mut().limits.set_psplim(PSP);
    let bus = m.core.bus().clone();
    m.core.arch_mut().reset(&bus, super::FLASH, true);
    let limits = m.state().limits;
    assert_eq!(
        (limits.msplim(), limits.psplim(), limits.larger()),
        (0, 0, 0)
    );
}

/// MSR to MSPLIM and to PSPLIM (`SYSm` 0x0A, 0x0B) writes `R[n][31:3]:'000'` [§C2.4.126 p.762] and keeps the larger:
/// from limits 0, MSR PSPLIM of PSP + 3, then MSR MSPLIM of 0 after the test set it above both.
#[test]
fn msr_to_each_limit_keeps_the_larger_limit() {
    // MSR PSPLIM, r1; MSR MSPLIM, r0; BKPT.
    let mut m = machine(&[0xF381, 0x880B, 0xF380, 0x880A, BKPT], &[]);
    let s = m.state_mut();
    (s.r[0], s.r[1]) = (0, PSP + 3);
    s.limits.set_msplim(MSP - 0x100);
    assert_eq!(m.halt(), CODE + 8);
    let limits = m.state().limits;
    assert_eq!(
        (limits.msplim(), limits.psplim(), limits.larger()),
        (0, PSP, PSP)
    );
}

/// A limit lowered by MSR takes effect at the next write of SP: MSPLIM above SP, then MSR MSPLIM of 0, then PUSH {r0}
/// completes, no STKOF.
#[test]
fn a_lowered_limit_takes_effect_at_the_next_write_of_sp() {
    // MSR MSPLIM, r0; PUSH {r0}; BKPT.
    let mut m = machine(&[0xF380, 0x880A, 0xB401, BKPT], &[]);
    m.state_mut().r[0] = 0;
    m.state_mut().limits.set_msplim(MSP + 0x10);
    assert_eq!(m.halt(), CODE + 6);
    assert_eq!((m.state().sp, m.state().cfsr), (MSP - 4, 0));
}

/// SUBS sp, sp, #0x20 (SUB (SP minus immediate) T2, S 1) with MSPLIM MSP less 0x10, and ADDS sp, sp, #0x20 (ADD (SP
/// plus immediate) T3, S 1) from MSP less 0x40 with MSPLIM MSP: `RSPCheck` raises STKOF before the flags are written
/// [§C2.4.237 p.938, §C2.4.3, §E2.1.356 p.2067], so N, Z, C, and V stay as they were, 1, 1, 0, 1.
#[test]
fn stkof_of_a_flag_setting_write_of_sp_leaves_the_flags() {
    for (code, sp, limit) in [
        ([0xF1BD, 0x0D20], MSP, MSP - 0x10),
        ([0xF11D, 0x0D20], MSP - 0x40, MSP),
    ] {
        let mut m = machine(&[code[0], code[1], BKPT], &[]);
        let s = m.state_mut();
        (s.sp, s.n, s.z, s.c, s.v) = (sp, 1, 1, 0, 1);
        s.limits.set_msplim(limit);
        assert_eq!(m.halt(), handler(HARD_FAULT), "{code:04x?}");
        let s = m.state();
        let flags = (s.cfsr, s.n, s.z, s.c, s.v);
        assert_eq!(flags, (STKOF, 1, 1, 0, 1), "{code:04x?}");
    }
}

/// CMP r0, r0 sets Z and C; SUB sp, #0x100 below MSPLIM raises STKOF; MOVS r0, #1 after it would overwrite Z: the
/// flags CMP wrote are kept for the raise, so the frame's RETPSR holds Z 1 and C 1 [§E2.1.335 p.2061 lines 26-27], and
/// its return address is the SUB's.
#[test]
fn a_write_of_sp_that_may_raise_keeps_the_live_flags() {
    let mut m = machine(&[0x4280, 0xB0C0, 0x2001, BKPT], &[]);
    m.state_mut().limits.set_msplim(LIMIT);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(m.frame(LIMIT)[6..], [CODE + 2, 0x6000_0000 | T]);
}

/// SUB sp, #0x100 below MSPLIM, then BKPT: the STKOF exit costs the raise's 3 cycles, more than the block's last exit,
/// 1 + 1; a deadline of 2 inside the block takes its stepping version, and the run is exact: the raise 3, the entry 12,
/// the handler's BKPT 3.
#[test]
fn a_stkof_dearer_than_the_rest_of_its_block_is_exact_at_a_deadline() {
    let mut m = machine(&[0xB0C0, BKPT], &[]);
    m.state_mut().limits.set_msplim(LIMIT);
    assert_eq!(m.run(2), sim::CoreState::Running);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!((m.cycles, m.state().cfsr), (3 + 12 + 3, STKOF));
}
