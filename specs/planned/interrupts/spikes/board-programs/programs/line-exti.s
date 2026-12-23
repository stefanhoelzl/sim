@ The rule for a line on EXTI line 0, interrupt 11: SWIER1 raises it, a write of 1 to RPR1 lowers it, IMR1.IM0 set.
    .include "common.inc"
    .equ WORD, 0
    .equ BIT, 1 << 11
    .macro EXTI0 offset
    ldr r0, =0x46022000
    movs r1, #1
    str r1, [r0, #\offset]
    ldr r1, [r0, #0x0C]
    dsb
    isb
    .endm
    .macro RAISE
    EXTI0 0x08
    .endm
    .macro LOWER
    EXTI0 0x0C
    .endm
    .macro SETUP
    EXTI0 0x80
    ldr r1, [r0, #0x80]
    str r1, [r10], #4               @ IMR1
    .endm
    .macro LABEL
    .thumb_func
h_irq11:
    .endm
    .include "line.inc"
