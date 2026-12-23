@ What every program shares: its vector table at the start of the code window, the log, and the default handler,
@ which link.ld gives to every vector without a handler of the program's.
@ r10 is the log's pointer into the data window, r11 the base of the System Control Space; no handler stacks them. A mark
@ goes through r3 (r2 for a register's value), which the exception entry stacks, so that a mark a handler preempts stays
@ whole: the store with its increment is one instruction.
    .syntax unified
    .cpu cortex-m33
    .thumb

    .equ SCS,       0xE000E000
    .equ ICTR,      0x004
    .equ SYST_CSR,  0x010
    .equ SYST_RVR,  0x014
    .equ SYST_CVR,  0x018
    .equ SYST_CALIB,0x01C
    .equ ISER,      0x100
    .equ ICER,      0x180
    .equ ISPR,      0x200
    .equ ICPR,      0x280
    .equ IABR,      0x300
    .equ IPR,       0x400
    .equ ICSR,      0xD04
    .equ SCR,       0xD10
    .equ SHPR1,     0xD18
    .equ SHPR2,     0xD1C
    .equ SHPR3,     0xD20
    .equ SHCSR,     0xD24
    .equ CFSR,      0xD28
    .equ HFSR,      0xD2C
    .equ BFAR,      0xD38

    .macro MARK value
    movw r3, #\value
    str r3, [r10], #4
    .endm

    @ Logs the System Control Space's word at `offset`.
    .macro LOGREG offset
    ldr r2, [r11, #\offset]
    str r2, [r10], #4
    .endm

    @ Writes `value` to the System Control Space's word at `offset`, complete and seen by the next instruction.
    .macro SET offset, value
    ldr r2, =\value
    str r2, [r11, #\offset]
    dsb
    isb
    .endm

    .section .text
    .global table
table:
    .word 0x2001D000
    .word start
    .word h_nmi, h_hard, h_mem, h_bus, h_usage
    .word unexpected, unexpected, unexpected, unexpected
    .word h_svc, h_dm, unexpected, h_pendsv, h_systick
    .rept 11
    .word unexpected
    .endr
    .word h_irq11, h_irq12
    .rept 36
    .word unexpected
    .endr
    .word h_irq49
    .rept 90
    .word unexpected
    .endr

    @ An exception the program doesn't expect: 0xDE00 with its number, CFSR, HFSR, BFAR, and the stacked pc; the end.
    .thumb_func
    .global unexpected
unexpected:
    mrs r3, ipsr
    orr r3, r3, #0xDE00
    str r3, [r10], #4
    LOGREG CFSR
    LOGREG HFSR
    LOGREG BFAR
    tst lr, #4
    ite eq
    mrseq r2, msp
    mrsne r2, psp
    ldr r2, [r2, #24]
    str r2, [r10], #4
    bkpt #0xEE

    .global start
    .thumb_func
