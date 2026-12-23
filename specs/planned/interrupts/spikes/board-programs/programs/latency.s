@ How many instructions run between what makes an exception due and its entry: a run of ADDS on r4 after each cause, whose
@ handler logs r4. Then how a handler's lowered line reaches the return: the entries of one raise.
    .include "common.inc"
    .macro COUNT tag:req, cause:vararg
    MARK \tag
    movs r4, #0
    \cause
    .rept 40
    adds r4, #1
    .endr
    .endm
    .macro PENDSV_ONLY
    ldr r0, =0x10000000
    movs r4, #0
    str r0, [r11, #ICSR]
    .endm
    .macro PENDSV_DSB
    PENDSV_ONLY
    dsb
    .endm
    .macro PENDSV_ISB
    PENDSV_ONLY
    isb
    .endm
    .macro PENDSV_BOTH
    PENDSV_ONLY
    dsb
    isb
    .endm
    .macro ISPR_ONLY
    movs r0, #1 << 5
    lsls r0, r0, #7                 @ interrupt 12
    movs r4, #0
    str r0, [r11, #ISPR]
    .endm
    .macro UNMASK
    cpsid i
    SET ICSR, 0x10000000
    movs r4, #0
    cpsie i
    .endm
    .macro LOWER_BASEPRI
    movs r0, #0x10
    msr basepri, r0
    SET ISPR, 1 << 12
    movs r0, #0
    movs r4, #0
    msr basepri, r0
    .endm
    .macro ENABLE
    SET ICER, 1 << 12
    SET ISPR, 1 << 12
    ldr r0, =1 << 12
    movs r4, #0
    str r0, [r11, #ISER]
    .endm
    .macro TIM6_ONLY
    ldr r0, =0x4000100C
    movs r1, #1
    str r1, [r0]
    .endm
    .macro TIM6_READ
    TIM6_ONLY
    ldr r1, [r0]
    .endm
    .macro TIM6_BOTH
    TIM6_READ
    dsb
    isb
    .endm
    .macro EXTI_ONLY
    ldr r0, =0x46022000
    movs r1, #1
    str r1, [r0, #8]
    .endm
    .macro EXTI_READ
    EXTI_ONLY
    ldr r1, [r0, #12]
    .endm
    .macro EXTI_BOTH
    EXTI_READ
    dsb
    isb
    .endm
start:
    movs r0, #0
    mov r8, r0                      @ how the handler lowers a line: 0 with a read back, a DSB, and an ISB, 1 alone
    ldr r0, =0x40001000
    movs r1, #1
    str r1, [r0, #0x14]             @ EGR.UG sets UIF
    ldr r0, =0x46022000
    str r1, [r0, #0x80]             @ IMR1.IM0
    SET IPR + 12, 0x40
    SET ISER, 3 << 11
    SET ISER + 4, 1 << 17
    COUNT 0xA1, PENDSV_ONLY
    COUNT 0xA2, PENDSV_DSB
    COUNT 0xA3, PENDSV_ISB
    COUNT 0xA4, PENDSV_BOTH
    COUNT 0xA5, ISPR_ONLY
    COUNT 0xA6, UNMASK
    COUNT 0xA7, LOWER_BASEPRI
    COUNT 0xA8, ENABLE
    COUNT 0xB1, TIM6_ONLY
    COUNT 0xB2, TIM6_READ
    COUNT 0xB3, TIM6_BOTH
    COUNT 0xC1, EXTI_ONLY
    COUNT 0xC2, EXTI_READ
    COUNT 0xC3, EXTI_BOTH
    movs r0, #1
    mov r8, r0
    COUNT 0xD1, TIM6_BOTH
    COUNT 0xD2, EXTI_BOTH
    MARK 0xD3
    bkpt #0
    .ltorg
    .thumb_func
h_pendsv:
    str r4, [r10], #4
    bx lr
    .thumb_func
h_irq12:
    str r4, [r10], #4
    bx lr
    .macro LOWERED address, value
    str r4, [r10], #4
    ldr r0, =\address
    movs r1, #\value
    cmp r8, #1
    bne 1f
    str r1, [r0]
    bx lr
1:  str r1, [r0]
    ldr r1, [r0]
    dsb
    isb
    bx lr
    .endm
    .thumb_func
h_irq49:
    LOWERED 0x4000100C, 0
    .thumb_func
h_irq11:
    LOWERED 0x4602200C, 1
