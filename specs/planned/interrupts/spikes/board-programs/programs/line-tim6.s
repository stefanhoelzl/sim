@ The rule for a line on TIM6, interrupt 49: UIF set once by EGR.UG, then DIER.UIE is the line, written 1 and 0.
    .include "common.inc"
    .equ WORD, 4
    .equ BIT, 1 << 17
    .macro LINE value
    ldr r0, =0x40001000
    movs r1, #\value
    str r1, [r0, #0x0C]
    ldr r1, [r0, #0x0C]
    dsb
    isb
    .endm
    .macro RAISE
    LINE 1
    .endm
    .macro LOWER
    LINE 0
    .endm
    .macro SETUP
    ldr r0, =0x40001000
    movs r1, #1
    str r1, [r0, #0x14]
    ldr r1, [r0, #0x10]
    str r1, [r10], #4               @ SR: UIF
    .endm
    .macro LABEL
    .thumb_func
h_irq49:
    .endm
    .include "line.inc"
