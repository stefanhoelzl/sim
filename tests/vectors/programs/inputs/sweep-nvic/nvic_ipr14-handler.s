@ NVIC_IPR14: a load and a store of each width at each place, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, NVIC_IPR14, 0, 0x40302010
    READ ldr.w, NVIC_IPR14, 0
    LOGREG NVIC_IPR14
    WRITE str.w, NVIC_IPR14, 0, 0x40302010
    WRITE str.w, NVIC_IPR14, 0, 0xB796A584
    LOGREG NVIC_IPR14
    WRITE str.w, NVIC_IPR14, 0, 0x40302010
    READ ldrh.w, NVIC_IPR14, 0
    LOGREG NVIC_IPR14
    WRITE str.w, NVIC_IPR14, 0, 0x40302010
    WRITE strh.w, NVIC_IPR14, 0, 0xA584
    LOGREG NVIC_IPR14
    WRITE str.w, NVIC_IPR14, 0, 0x40302010
    READ ldrh.w, NVIC_IPR14, 2
    LOGREG NVIC_IPR14
    WRITE str.w, NVIC_IPR14, 0, 0x40302010
    WRITE strh.w, NVIC_IPR14, 2, 0xB796
    LOGREG NVIC_IPR14
    WRITE str.w, NVIC_IPR14, 0, 0x40302010
    READ ldrb.w, NVIC_IPR14, 0
    LOGREG NVIC_IPR14
    WRITE str.w, NVIC_IPR14, 0, 0x40302010
    WRITE strb.w, NVIC_IPR14, 0, 0x84
    LOGREG NVIC_IPR14
    WRITE str.w, NVIC_IPR14, 0, 0x40302010
    READ ldrb.w, NVIC_IPR14, 1
    LOGREG NVIC_IPR14
    WRITE str.w, NVIC_IPR14, 0, 0x40302010
    WRITE strb.w, NVIC_IPR14, 1, 0xA5
    LOGREG NVIC_IPR14
    WRITE str.w, NVIC_IPR14, 0, 0x40302010
    READ ldrb.w, NVIC_IPR14, 2
    LOGREG NVIC_IPR14
    WRITE str.w, NVIC_IPR14, 0, 0x40302010
    WRITE strb.w, NVIC_IPR14, 2, 0x96
    LOGREG NVIC_IPR14
    WRITE str.w, NVIC_IPR14, 0, 0x40302010
    READ ldrb.w, NVIC_IPR14, 3
    LOGREG NVIC_IPR14
    WRITE str.w, NVIC_IPR14, 0, 0x40302010
    WRITE strb.w, NVIC_IPR14, 3, 0xB7
    LOGREG NVIC_IPR14
    bx lr
