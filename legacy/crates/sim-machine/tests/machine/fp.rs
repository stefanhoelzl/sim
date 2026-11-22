//! FP context and exceptions end to end (specs/architecture/fp-and-stack-limit.md "Guarantees", L2): real
//! FP instructions in Thread mode, an exception taken with the FP context in the three stacking modes, the
//! handler with and without an FP instruction, NOCP in unprivileged Thread mode, and CMSIS `CoreValidation`'s
//! `TC_CoreFunc_FPSCR`. The per-rule unit tests are in sim-cortex-m (`core/tests.rs`, `exception/lazy_fp/tests.rs`);
//! these run the whole path: decode, translation, the FP check, the exception model and the core window. The
//! programs are in firmware.s.

use crate::support::*;

/// SRAM offsets the programs write (firmware.s).
const H_LR: u32 = 76;
const H_FPCCR: u32 = 80;
const H_FPCAR: u32 = 84;
const H_SP: u32 = 88;
const H_SLOT: u32 = 92;
const H_FPCCR2: u32 = 96;
const H_SLOT2: u32 = 100;
const CFG_FPCCR: u32 = 104;
const CFG_HFP: u32 = 108;
const CTRL_FP: u32 = 112;
const CTRL_RET: u32 = 116;

/// The initial SP of the test firmware (the top of SRAM) and the sentinel it fills below it.
const SP0: u32 = 0x2001_0000;
const SENTINEL: u32 = 0xDEAD_BEEF;
/// S0 = 1.5, S1 = 2.5 set by the thread; 4.0 set by the handler.
const S0: u32 = 0x3FC0_0000;
const S1: u32 = 0x4020_0000;
/// `FPCCR.ASPEN`, `LSPEN`, `LSPACT` (bit 0).
const ASPEN: u32 = 1 << 31;
const LSPEN: u32 = 1 << 30;
const LSPACT: u32 = 1;
/// `CONTROL.FPCA`.
const FPCA: u32 = 4;
/// `EXC_RETURN` from Thread mode on MSP: with an extended (FP) frame and with a basic one.
const EXC_RETURN_EXTENDED: u32 = 0xFFFF_FFA8;
const EXC_RETURN_BASIC: u32 = 0xFFFF_FFB8;

/// The words of the extended frame above the integer registers: S0..S15 then FPSCR (at +0x40).
const FRAME_FP: u32 = 0x20;
const EXTENDED_FRAME: u32 = 0x68;
const BASIC_FRAME: u32 = 0x20;

/// Runs `fp_exc_test` with `fpccr` programmed and, if `handler_fp`, an FP instruction in the handler.
fn run_exception(fpccr: u32, handler_fp: bool) -> Testbed {
    let mut r = testbed(FP_EXC);
    assert!(r.m.write_memory(SRAM + CFG_FPCCR, &fpccr.to_le_bytes()));
    assert!(r.m.write_memory(SRAM + CFG_HFP, &u32::from(handler_fp).to_le_bytes()));
    r.m.run_for(us(20)).unwrap();
    r
}

fn word_at(r: &Testbed, addr: u32) -> u32 {
    let mut b = [0; 4];
    assert!(r.m.read_memory(addr, &mut b));
    u32::from_le_bytes(b)
}

#[test]
fn lazy_stacking_reserves_the_frame_on_entry() {
    let r = run_exception(ASPEN | LSPEN, true);
    let sp = SP0 - EXTENDED_FRAME;
    assert_eq!(
        r.word(CTRL_FP) & FPCA,
        FPCA,
        "the first FP instruction created the context"
    );
    assert_eq!(r.word(H_LR), EXC_RETURN_EXTENDED);
    assert_eq!(r.word(H_SP), sp);
    assert_eq!(r.word(H_FPCAR), sp + FRAME_FP, "FPCAR: the reserved area");
    assert_eq!(
        r.word(H_FPCCR) & LSPACT,
        LSPACT,
        "lazy preservation pending"
    );
    assert_eq!(r.word(H_SLOT), SENTINEL, "nothing stored on entry");
}

#[test]
fn the_handlers_first_fp_instruction_fills_the_reserved_frame() {
    let r = run_exception(ASPEN | LSPEN, true);
    let area = SP0 - EXTENDED_FRAME + FRAME_FP;
    assert_eq!(
        r.word(H_FPCCR2) & LSPACT,
        0,
        "the handler's FP instruction preserved the context"
    );
    assert_eq!((r.word(H_SLOT2), word_at(&r, area + 4)), (S0, S1));
    assert_eq!(
        word_at(&r, area + 0x40),
        0,
        "FPSCR: FPDSCR at the context's creation"
    );
    assert_eq!(
        (r.word(A), r.word(B)),
        (S0, S1),
        "the thread's S0, S1 after the unstacking"
    );
    assert_eq!(r.word(CTRL_RET) & FPCA, FPCA);
}

#[test]
fn a_handler_without_fp_never_stores_the_reserved_frame() {
    let r = run_exception(ASPEN | LSPEN, false);
    let sp = SP0 - EXTENDED_FRAME;
    assert_eq!(r.word(H_LR), EXC_RETURN_EXTENDED);
    assert_eq!(r.word(H_FPCCR) & LSPACT, LSPACT);
    assert_eq!(
        r.word(H_FPCCR2) & LSPACT,
        LSPACT,
        "still pending at the end of the handler"
    );
    for i in 0..17 {
        assert_eq!(
            word_at(&r, sp + FRAME_FP + 4 * i),
            SENTINEL,
            "word {i} of the reserved area"
        );
    }
    assert_eq!(
        (r.word(A), r.word(B)),
        (S0, S1),
        "the registers were never touched"
    );
    assert_eq!(r.word(CTRL_RET) & FPCA, FPCA);
}

#[test]
fn without_lspen_the_fp_context_is_stacked_on_entry() {
    let r = run_exception(ASPEN, false);
    assert_eq!(r.word(H_LR), EXC_RETURN_EXTENDED);
    assert_eq!(r.word(H_SP), SP0 - EXTENDED_FRAME);
    assert_eq!(r.word(H_FPCCR) & LSPACT, 0, "no lazy preservation");
    assert_eq!(r.word(H_SLOT), S0, "S0 is in the frame on entry");
    assert_eq!(word_at(&r, SP0 - EXTENDED_FRAME + FRAME_FP + 4), S1);
    assert_eq!((r.word(A), r.word(B)), (S0, S1));
}

#[test]
fn without_aspen_an_fp_instruction_creates_no_context_and_the_frame_is_basic() {
    let r = run_exception(0, false);
    assert_eq!(r.word(CTRL_FP) & FPCA, 0, "no automatic context");
    assert_eq!(r.word(H_LR), EXC_RETURN_BASIC);
    assert_eq!(r.word(H_SP), SP0 - BASIC_FRAME);
    assert_eq!(r.word(H_FPCCR) & LSPACT, 0);
    assert_eq!(
        (r.word(A), r.word(B)),
        (S0, S1),
        "the FP registers are untouched by the exception"
    );
    assert_eq!(r.word(CTRL_RET) & FPCA, 0);
}

#[test]
fn an_fp_instruction_with_privileged_only_cp10_is_nocp_in_unprivileged_thread_mode() {
    let mut r = testbed(FP_NOCP_USER);
    r.m.run_for(us(5)).unwrap();
    assert_eq!(
        r.word(IPSR_AT),
        3,
        "HardFault: the disabled UsageFault escalates"
    );
    assert_eq!(r.word(HFSR_AT) & (1 << 30), 1 << 30, "FORCED");
    assert_eq!(r.word(CFSR_AT), 1 << 19, "UFSR.NOCP");
    assert_eq!(r.word(A), 0, "the instruction after the VMOV did not run");
}

/// `TC_CoreFunc_FPSCR`: the complement of FPSCR written and read back differs from the original (CMSIS asserts
/// only that); here it is the writable bits of the register (`FPSCR_BITS`), and the restore is exact.
#[test]
fn fpscr_holds_exactly_its_implemented_bits_and_restores() {
    let mut r = testbed(FPSCR_PROGRAM);
    r.m.run_for(us(5)).unwrap();
    let (original, complement, restored) = (r.word(A), r.word(B), r.word(C));
    assert_ne!(complement, original, "TC_CoreFunc_FPSCR");
    assert_eq!(
        complement,
        !original & 0xF7C0_009F,
        "N, Z, C, V, AHP, DN, FZ, RMode, IDC and the flags"
    );
    assert_eq!(restored, original);
}
