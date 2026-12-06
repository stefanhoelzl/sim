//! The runner's hardware: the memory and the system control space by volatile accesses, the special registers, and
//! the assembly of the gate, the collect entries, and the compare's loop. Every `unsafe` of the runner is here.
#![expect(
    unsafe_code,
    reason = "the runner writes the core's registers and memory directly"
)]

use core::arch::{asm, global_asm};
use core::ptr::{read_volatile, write_volatile};

/// The word at `a`.
pub(crate) fn r32(a: u32) -> u32 {
    // SAFETY: `a` is a word-aligned address of SRAM or of the system control space, mapped on the STM32U575.
    unsafe { read_volatile(a as *const u32) }
}

/// Writes the word `v` at `a`.
pub(crate) fn w32(a: u32, v: u32) {
    // SAFETY: as `r32`; the runner owns the memory it writes, and a register write is the setup's own.
    unsafe { write_volatile(a as *mut u32, v) }
}

/// Writes the byte `v` at `a`.
pub(crate) fn w8(a: u32, v: u8) {
    // SAFETY: as `w32`, a byte of the code window.
    unsafe { write_volatile(a as *mut u8, v) }
}

/// Writes the halfword `v` at `a`, a multiple of 2.
pub(crate) fn w16(a: u32, v: u16) {
    // SAFETY: as `w32`, a halfword of the code window.
    unsafe { write_volatile(a as *mut u16, v) }
}

/// The `n` words of memory from `a`.
pub(crate) fn words(a: u32, n: usize) -> &'static mut [u32] {
    // SAFETY: `a..a + 4n` is a span of SRAM the runner owns (a window, the shadow, the batch), word-aligned; no other
    // reference to it lives while the slice does, the case being stopped.
    unsafe { core::slice::from_raw_parts_mut(a as *mut u32, n) }
}

/// A DSB and an ISB: the MPU's and the code's changes take effect.
pub(crate) fn barrier() {
    // SAFETY: barriers change no state but the order of accesses.
    unsafe { asm!("dsb", "isb", options(nostack, preserves_flags)) }
}

/// Writes `m` to `DCRDR` and halts at a BKPT, for the debugger.
pub(crate) fn halt_with(m: u32) {
    w32(super::DCRDR, m);
    // SAFETY: with halting debug on, a BKPT halts the core; the debugger resumes it.
    unsafe { asm!("bkpt #0x42", options(nostack)) }
}

/// A BKPT in the `HardFault` handler, the self-test's: with halting debug and `DebugMonitor` off, a lockup.
pub(crate) fn bkpt() {
    // SAFETY: the self-test asks for the lockup; the host resets the core.
    unsafe { asm!("bkpt #0x43", options(nostack)) }
}

/// Waits for the debugger to halt the core.
pub(crate) fn idle() -> ! {
    loop {
        // SAFETY: a NOP.
        unsafe { asm!("nop", options(nomem, nostack, preserves_flags)) }
    }
}

/// Sets `BASEPRI` and `CONTROL.nPRIV` in the `DebugMonitor` handler, then the monitor: an LDREX of `size` at `addr`, or a
/// CLREX (the exception return into the case clears it again, which is why such cases go to the debugger).
pub(crate) fn dm_specials(basepri: u32, npriv: u32, monitor: Option<(u32, u32)>) {
    // SAFETY: in Handler mode, privileged; BASEPRI and nPRIV act after the exception return into the case.
    unsafe {
        asm!("msr basepri, {0}", in(reg) basepri, options(nostack));
        asm!("msr control, {0}", "isb", in(reg) npriv & 1, options(nostack));
        asm!("clrex", options(nostack));
        match monitor {
            Some((a, 1)) => asm!("ldrexb {0}, [{1}]", out(reg) _, in(reg) a, options(nostack)),
            Some((a, 2)) => asm!("ldrexh {0}, [{1}]", out(reg) _, in(reg) a, options(nostack)),
            Some((a, _)) => asm!("ldrex {0}, [{1}]", out(reg) _, in(reg) a, options(nostack)),
            None => {}
        }
    }
}

unsafe extern "C" {
    static mut LAUNCH: [u32; 32];
    static mut DMREC: [u32; 16];
    fn trampoline() -> !;
    fn fast_equal(a: *const u32, b: *const u32, n: usize) -> usize;
}

/// The trampoline's launch record in the gate.
#[expect(
    clippy::deref_addrof,
    reason = "a static only through its raw pointer, as the 2024 edition asks"
)]
pub(crate) fn launch() -> &'static mut [u32; 32] {
    // SAFETY: the gate's record, which only the runner's Thread code writes, while no case runs.
    unsafe { &mut *(&raw mut LAUNCH) }
}

/// The `DebugMonitor` launch record in the gate.
#[expect(
    clippy::deref_addrof,
    reason = "a static only through its raw pointer, as the 2024 edition asks"
)]
pub(crate) fn dmrec() -> &'static mut [u32; 16] {
    // SAFETY: as `launch`.
    unsafe { &mut *(&raw mut DMREC) }
}

/// What the collect entry saved: R4 to R11, the frame's address, `EXC_RETURN`, MSP, PSP, CONTROL, `PRIMASK`, `FAULTMASK`,
/// `BASEPRI`.
#[expect(
    clippy::deref_addrof,
    reason = "a static only through its raw pointer, as the 2024 edition asks"
)]
pub(crate) fn saved() -> [u32; 16] {
    // SAFETY: written by the collect entry before it calls the runner, read after.
    unsafe { *(&raw const SAVE) }
}

/// Branches to the case through the trampoline in the gate.
pub(crate) fn enter_case() -> ! {
    // SAFETY: the launch record is set; the trampoline never returns, the case's collect enters the runner again.
    unsafe { trampoline() }
}

/// The equal words of `a` and `b` before their first group of four that differs (a multiple of 4 words each).
pub(crate) fn equal(a: &[u32], b: &[u32]) -> usize {
    let n = a.len().min(b.len()) & !3;
    // SAFETY: both slices hold `n` words.
    unsafe { fast_equal(a.as_ptr(), b.as_ptr(), n) }
}

global_asm!(
    r#"
    .syntax unified
    .thumb

    .section .vectors,"a"
    .p2align 10
    .global VECTORS
VECTORS:
    .word 0x2003FFC0
    .word reset_entry
    .word nmi_stub
    .rept 9
    .word fault_stub
    .endr
    .word dm_stub
    .rept 128
    .word fault_stub
    .endr

    .section .gate,"awx"
    .p2align 2
    .macro REOPEN
    movw r0, #0xED98
    movt r0, #0xE000
    movs r1, #0
    str r1, [r0]
    adr.w r2, LAUNCH
    ldr r1, [r2, #100]
    str r1, [r0, #0x18]
    ldr r1, [r2, #104]
    str r1, [r0, #0x20]
    movw r0, #0xEDFC
    movt r0, #0xE000
    ldr r1, [r0]
    bic r1, r1, #0x60000
    str r1, [r0]
    dsb
    isb
    .endm

    .global fault_stub
    .type fault_stub,%function
    .thumb_func
fault_stub:
    REOPEN
    b.w fault_entry

    .global dm_stub
    .type dm_stub,%function
    .thumb_func
dm_stub:
    REOPEN
    b.w dm_entry

    .global nmi_stub
    .type nmi_stub,%function
    .thumb_func
nmi_stub:
    REOPEN
    b.w nmi_collect

    .global dm_go
    .type dm_go,%function
    .thumb_func
dm_go:
    adr.w r2, LAUNCH
    ldr r0, [r2, #116]
    cmp r0, #0
    beq 1f
    movw r1, #0xED98
    movt r1, #0xE000
    movs r0, #0
    str r0, [r1]
    str r0, [r1, #0x18]
    str r0, [r1, #0x20]
1:
    adr.w r12, DMREC
    ldr r0, [r12, #0]
    movw r1, #0xEDFC
    movt r1, #0xE000
    str r0, [r1]
    ldr r0, [r12, #8]
    msr msp, r0
    ldr r0, [r12, #12]
    msr psp, r0
    ldr lr, [r12, #4]
    add.w r12, r12, #16
    ldm.w r12, {{r4-r11}}
    dsb
    isb
    bx lr

    .global trampoline
    .type trampoline,%function
    .thumb_func
trampoline:
    adr.w r12, LAUNCH
    ldr r0, [r12, #0]
    movw r1, #0xEDF8
    movt r1, #0xE000
    str r0, [r1]
    ldr r0, [r12, #116]
    cmp r0, #0
    beq 4f
    movw r1, #0xED98
    movt r1, #0xE000
    movs r0, #0
    str r0, [r1]
    str r0, [r1, #0x18]
    str r0, [r1, #0x20]
    dsb
    isb
4:
    ldr r0, [r12, #4]
    ldr r1, [r12, #8]
    clrex
    cmp r1, #1
    bne 1f
    ldrexb r2, [r0]
    b 3f
1:
    cmp r1, #2
    bne 2f
    ldrexh r2, [r0]
    b 3f
2:
    cmp r1, #4
    bne 3f
    ldrex r2, [r0]
3:
    ldr r0, [r12, #12]
    msr psp, r0
    ldr r0, [r12, #16]
    msr basepri, r0
    ldr r0, [r12, #20]
    msr primask, r0
    ldr r0, [r12, #24]
    msr faultmask, r0
    ldr r0, [r12, #28]
    // MSR APSR_nzcvqg, r0 (GE included), by its encoding: the assembler takes the GE mask only with the DSP extension.
    .short 0xf380, 0x8c00
    ldr r0, [r12, #32]
    msr msp, r0
    ldr r0, [r12, #36]
    msr control, r0
    isb
    add.w r12, r12, #40
    ldm.w r12, {{r0-r12, lr}}
    ldr.w pc, LAUNCH_PC

    .p2align 2
    .global LAUNCH
LAUNCH:
    .space 96
LAUNCH_PC:
    .space 32
    .global SCRATCH_TOP
    .space 64
SCRATCH_TOP:
    .global DMREC
DMREC:
    .space 64

    .section .text.runner_entries,"ax"
    .p2align 2
    .global dm_entry
    .type dm_entry,%function
    .thumb_func
dm_entry:
    movw r0, #:lower16:DMREC
    movt r0, #:upper16:DMREC
    ldr r1, [r0, #60]
    cmp r1, #1
    bne.w nmi_collect
    movs r1, #0
    str r1, [r0, #60]
    movw r2, #0x0000
    movt r2, #0x2004
    msr msp, r2
    bl dm_launch
    b.w dm_go

    .global nmi_collect
    .type nmi_collect,%function
    .thumb_func
nmi_collect:
    tst lr, #8
    bne 1f
    bx lr
1:
    tst lr, #4
    ite eq
    mrseq r0, msp
    mrsne r0, psp
    movs r2, #0
    msr msplim, r2
    msr psplim, r2
    movw r1, #:lower16:SAVE
    movt r1, #:upper16:SAVE
    stm r1, {{r4-r11}}
    str r0, [r1, #32]
    str lr, [r1, #36]
    mrs r2, msp
    str r2, [r1, #40]
    mrs r2, psp
    str r2, [r1, #44]
    mrs r2, control
    str r2, [r1, #48]
    mrs r2, primask
    str r2, [r1, #52]
    mrs r2, faultmask
    str r2, [r1, #56]
    mrs r2, basepri
    str r2, [r1, #60]
    movw r2, #0x0000
    movt r2, #0x2004
    msr msp, r2
    bl collect
    b return_to_thread

    .global fault_entry
    .type fault_entry,%function
    .thumb_func
fault_entry:
    movs r2, #0
    msr msplim, r2
    msr psplim, r2
    mrs r0, ipsr
    tst lr, #4
    ite eq
    mrseq r1, msp
    mrsne r1, psp
    mov r3, lr
    movw r12, #0x0000
    movt r12, #0x2004
    msr msp, r12
    bl fault
    b return_to_thread

    .global return_to_thread
    .type return_to_thread,%function
    .thumb_func
return_to_thread:
    movw r0, #0xFFE0
    movt r0, #0x2003
    movs r1, #0
    str r1, [r0, #0]
    str r1, [r0, #4]
    str r1, [r0, #8]
    str r1, [r0, #12]
    str r1, [r0, #16]
    str r1, [r0, #20]
    movw r2, #:lower16:thread_entry
    movt r2, #:upper16:thread_entry
    bic r2, r2, #1
    str r2, [r0, #24]
    mov.w r2, #0x01000000
    str r2, [r0, #28]
    msr msp, r0
    msr control, r1
    isb
    msr primask, r1
    msr basepri, r1
    msr faultmask, r1
    mvn lr, #0x47
    bx lr

    .global thread_entry
    .type thread_entry,%function
    .thumb_func
thread_entry:
    movw r0, #0xFFC0
    movt r0, #0x2003
    mov sp, r0
    bl runner_main
    b .

    .global reset_entry
    .type reset_entry,%function
    .thumb_func
reset_entry:
    movw r0, #0xFFC0
    movt r0, #0x2003
    mov sp, r0
    movw r0, #:lower16:__sbss
    movt r0, #:upper16:__sbss
    movw r1, #:lower16:__ebss
    movt r1, #:upper16:__ebss
    movs r2, #0
5:
    cmp r0, r1
    bhs 6f
    str r2, [r0], #4
    b 5b
6:
    bl runner_init
    b thread_entry

    .section .text.fast_equal,"ax"
    .p2align 2
    .global fast_equal
    .type fast_equal,%function
    .thumb_func
fast_equal:
    push {{r4-r10, lr}}
    mov r12, r0
    add.w r2, r0, r2, lsl #2
1:
    cmp r0, r2
    bhs 3f
    ldm r0!, {{r3-r6}}
    ldm r1!, {{r7-r10}}
    eor r3, r3, r7
    eor r4, r4, r8
    eor r5, r5, r9
    eor r6, r6, r10
    orr r3, r3, r4
    orr r5, r5, r6
    orrs r3, r3, r5
    beq 1b
    subs r0, #16
3:
    sub r0, r0, r12
    lsrs r0, r0, #2
    pop {{r4-r10, pc}}
"#
);

/// The words the collect entry saves, written by its assembly.
#[unsafe(no_mangle)]
static mut SAVE: [u32; 16] = [0; 16];

/// The assembly's entries into the runner: the reset's init, Thread mode's main loop, the `DebugMonitor` launch, the
/// collect, and a fault.
#[unsafe(no_mangle)]
extern "C" fn runner_init() {
    crate::runner_init();
}

#[unsafe(no_mangle)]
extern "C" fn runner_main() -> ! {
    crate::runner_main()
}

#[unsafe(no_mangle)]
extern "C" fn dm_launch() {
    crate::dm_launch();
}

#[unsafe(no_mangle)]
extern "C" fn collect() {
    crate::collect();
}

#[unsafe(no_mangle)]
extern "C" fn fault(ipsr: u32, frame: u32) {
    crate::fault(ipsr, frame);
}
