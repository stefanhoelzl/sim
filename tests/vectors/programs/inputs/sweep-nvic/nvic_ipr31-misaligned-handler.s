@ NVIC_IPR31: a load and a store of each width at each place that the width doesn't divide, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    READ ldr.w, NVIC_IPR31, 1
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    WRITE str.w, NVIC_IPR31, 1, 0xB796A5
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    READ ldr.w, NVIC_IPR31, 2
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    WRITE str.w, NVIC_IPR31, 2, 0xFFFFFFFF
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    READ ldr.w, NVIC_IPR31, 3
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    WRITE str.w, NVIC_IPR31, 3, 0xFFFFFFFF
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    READ ldrh.w, NVIC_IPR31, 1
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    WRITE strh.w, NVIC_IPR31, 1, 0x96A5
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    READ ldrh.w, NVIC_IPR31, 3
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    WRITE strh.w, NVIC_IPR31, 3, 0xFFFF
    LOGREG NVIC_IPR31
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
