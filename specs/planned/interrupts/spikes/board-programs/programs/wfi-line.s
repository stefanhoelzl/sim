@ A line wakes WFI: TIM6 counts 1000 cycles once and sets UIF with UIE set, which raises interrupt 49; the SysTick is off.
@ First unmasked, the handler before the next mark; then under PRIMASK, which wakes the core and takes nothing.
    .include "common.inc"
    .macro ARM_TIMER
    ldr r0, =0x40001000
    movs r1, #0
    str r1, [r0, #0x0C]             @ DIER
    str r1, [r0, #0x10]             @ SR
    movw r1, #999
    str r1, [r0, #0x2C]             @ ARR
    movs r1, #1
    str r1, [r0, #0x0C]             @ UIE
    movs r1, #9
    str r1, [r0]                    @ OPM and CEN
    ldr r1, [r0]
    dsb
    .endm
start:
    SET ISER + 4, 1 << 17
    MARK 1
    ARM_TIMER
    wfi
    isb
    MARK 2
    cpsid i
    ARM_TIMER
    wfi
    MARK 3
    LOGREG ISPR + 4
    cpsie i
    isb
    MARK 4
    bkpt #0
    .thumb_func
h_irq49:
    MARK 0x31
    ldr r0, =0x40001000
    movs r1, #0
    str r1, [r0, #0x0C]
    ldr r1, [r0, #0x0C]
    dsb
    bx lr
