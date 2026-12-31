@ What the FP programs share beside accesses.inc, which this file includes: the FPU's registers, S0 to S31 from the
@ image and into the log, a frame's FP words, FPCAR, a stack limit, EXC_RETURN, a frame built by hand, the FP loads and
@ stores, and a switch of two threads (tests/vectors/README.md, "The programs"). A program includes this file in place
@ of common.inc.
@
@ As in common.inc, a macro uses R2 and R3 alone, SWITCH also R0 and R1; LOGFPFRAME, LOGBEHIND, and SWITCH change the
@ flags. A macro whose comment doesn't say that it runs an FP instruction runs none, and so starts no lazy save.
    .include "accesses.inc"
    .fpu fpv5-sp-d16

@ The FPU's registers, as offsets from R11.
    .equ CPACR, 0xD88
    .equ FPCCR, 0xF34
    .equ FPCAR, 0xF38
    .equ FPDSCR, 0xF3C
    .equ MVFR0, 0xF40
    .equ MVFR1, 0xF44
    .equ MVFR2, 0xF48

@ The page of the data window for FP loads, stores, and saves, away from the log and the counter; and in it the record
@ of SWITCH: which thread runs, 0 or 4, and the process stack pointer of each.
    .equ FP_PAGE, 0x20019000
    .equ THREADS, 0x20019F00

@ Loads S\first to S\last with \base + n, n the register's number, from words here in the image: an FP instruction.
    .macro SINGLES first, last, base
    adr.w r2, .Lsingles\@
    vldm r2, {s\first-s\last}
    b .Lbehind\@
    .balign 4
.Lsingles\@:
    .set single, \first
    .rept \last - \first + 1
    .word (\base) + single
    .set single, single + 1
    .endr
.Lbehind\@:
    .endm

@ Logs S\first to S\last, or \reg alone: an FP instruction.
    .macro LOGSINGLES first, last
    vstm r10!, {s\first-s\last}
    .endm
    .macro LOGSINGLE reg
    vstm r10!, {\reg}
    .endm

@ Sets FPSCR to `value`, and logs it: each an FP instruction.
    .macro STATUS value
    VALUE r2, \value
    vmsr fpscr, r2
    .endm
    .macro LOGSTATUS
    vmrs r2, fpscr
    LOG r2
    .endm

@ Logs CONTROL, whose bit 2 is FPCA.
    .macro LOGCONTROL
    mrs r2, control
    LOG r2
    .endm

@ In a handler, R3 at the frame of its entry on the stack that LR names.
    .macro FRAME_IN_R3
    tst lr, #4
    ite eq
    mrseq r3, msp
    mrsne r3, psp
    .endm

@ In a handler, logs the FP words of its entry's frame, S0 to S15 and FPSCR, where LR's FType is 0; nothing where it is
@ 1.
    .macro LOGFPFRAME
    FRAME_IN_R3
    tst lr, #16
    bne .Lbasic\@
    .irp offset, 0x20, 0x24, 0x28, 0x2C, 0x30, 0x34, 0x38, 0x3C, 0x40, 0x44, 0x48, 0x4C, 0x50, 0x54, 0x58, 0x5C, 0x60
    ldr r2, [r3, #\offset]
    LOG r2
    .endr
.Lbasic\@:
    .endm

@ In a handler, logs the reserved word behind FPSCR in the FP frame of its entry.
    .macro LOGBEHIND
    FRAME_IN_R3
    ldr r2, [r3, #0x64]
    LOG r2
    .endm

@ Writes `value` to the word at `offset` in the stack window.
    .macro STACK_WORD offset, value
    VALUE r3, STACK_WINDOW + \offset
    VALUE r2, \value
    str r2, [r3]
    .endm

@ Sets FPCAR to `offset` in the page, or to the address of the built register `name`; there for the next instruction.
    .macro FPCAR_PAGE offset
    STORE FPCAR, FP_PAGE + \offset
    .endm
    .macro FPCAR_AT name
    add r2, r11, #\name
    str r2, [r11, #FPCAR]
    dsb
    isb
    .endm

@ Logs `count` words from `offset` on: of the page, or of the stack window.
    .macro LOGSTACK offset, count
    VALUE r3, STACK_WINDOW + \offset
    .rept \count
    ldr r2, [r3], #4
    LOG r2
    .endr
    .endm
    .macro LOGPAGE offset, count
    VALUE r3, FP_PAGE + \offset
    .rept \count
    ldr r2, [r3], #4
    LOG r2
    .endr
    .endm

@ Sets the stack limit `name`, msplim or psplim, to `offset` in the stack window.
    .macro LIMIT name, offset
    VALUE r2, STACK_WINDOW + \offset
    msr \name, r2
    .endm

@ In a handler, LR the EXC_RETURN value 0xFFFFFF00 + `low`.
    .macro RETURN low
    mvn lr, #0xFF - \low
    .endm

@ Builds a basic frame at `offset` in the stack window: R0 to R3, R12, and LR with \base to \base + 5, the return
@ address the numbered label `to`, and the xPSR `psr`.
    .macro FRAME offset, to, psr, base
    VALUE r3, STACK_WINDOW + \offset
    .irp word, 0, 1, 2, 3, 4, 5
    VALUE r2, (\base) + \word
    str r2, [r3, #4 * \word]
    .endr
    adr.w r2, \to
    str r2, [r3, #24]
    VALUE r2, \psr
    str r2, [r3, #28]
    .endm

@ Writes the FP words of a frame at `offset` in the stack window: \base + n for Sn, and FPSCR `status`.
    .macro FPFRAME offset, base, status
    VALUE r3, STACK_WINDOW + \offset + 0x20
    .irp word, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    VALUE r2, (\base) + \word
    str r2, [r3], #4
    .endr
    VALUE r2, \status
    str r2, [r3]
    .endm

@ The FP loads and stores, at `offset` in the page, each an FP instruction; of VPUSH and VPOP the stack pointer goes
@ there for the one instruction.
    .macro VLDR_PAGE reg, offset
    VALUE r2, FP_PAGE + \offset
    vldr \reg, [r2]
    .endm
    .macro VSTR_PAGE reg, offset
    VALUE r2, FP_PAGE + \offset
    vstr \reg, [r2]
    .endm
    .macro VLDM_PAGE offset, first, last
    VALUE r2, FP_PAGE + \offset
    vldm r2, {s\first-s\last}
    .endm
    .macro VSTM_PAGE offset, first, last
    VALUE r2, FP_PAGE + \offset
    vstm r2, {s\first-s\last}
    .endm
    .macro VPUSH_PAGE offset, first, last
    VALUE r2, FP_PAGE + \offset + 4 * (\last - \first + 1)
    mov r3, sp
    mov sp, r2
    vpush {s\first-s\last}
    mov sp, r3
    .endm
    .macro VPOP_PAGE offset, first, last
    VALUE r2, FP_PAGE + \offset
    mov r3, sp
    mov sp, r2
    vpop {s\first-s\last}
    mov sp, r3
    .endm

@ VMOV of R`from` to S`to` in an IT block of the condition `cond`: an FP instruction where it holds.
    .macro VMOV_IF cond, to, from
    it \cond
    vmov\cond \to, \from
    .endm

@ The FP word `word`, first halfword first, which the assembler has no instruction for.
    .macro FP_WORD word
    .inst.w \word
    .endm

@ The second of two threads, which SWITCH starts: at the numbered label `to`, on the process stack at `offset` in the
@ stack window, with no FP context, R0 0x200, and R4 to R9 0. The first runs already.
    .macro THREAD offset, to
    FRAME \offset, \to, 1 << 24, 0x200
    sub r3, r3, #28
    mvn r2, #0x43
    str r2, [r3, #24]
    VALUE r2, THREADS
    str r3, [r2, #8]
    .endm

@ PendSV's handler, whole: it switches the two threads as FreeRTOS does. It saves R4 to R9 and LR on the running one's
@ process stack, and S16 to S31 where LR's FType is 0, and loads the other's. S16's store is an FP instruction, which
@ saves S0 to S15 first.
    .macro SWITCH
    mrs r0, psp
    tst lr, #16
    it eq
    vstmdbeq r0!, {s16-s31}
    stmdb r0!, {r4-r9, lr}
    VALUE r3, THREADS
    ldr r2, [r3]
    add r1, r3, r2
    str r0, [r1, #4]
    eor r2, r2, #4
    str r2, [r3]
    add r1, r3, r2
    ldr r0, [r1, #4]
    ldmia r0!, {r4-r9, lr}
    tst lr, #16
    it eq
    vldmiaeq r0!, {s16-s31}
    msr psp, r0
    isb
    bx lr
    .endm
