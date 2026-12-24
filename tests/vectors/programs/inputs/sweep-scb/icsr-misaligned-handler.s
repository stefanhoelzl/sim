@ ICSR: a load and a store of each width at each place that the width doesn't divide, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, ICSR, 0, 0xA000000
    READ ldr.w, ICSR, 1
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 1, 0x140000
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    READ ldr.w, ICSR, 2
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 2, 0x1400
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    READ ldr.w, ICSR, 3
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 3, 0x14
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    READ ldrh.w, ICSR, 1
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE strh.w, ICSR, 1, 0xFFFF
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    READ ldrh.w, ICSR, 3
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE strh.w, ICSR, 3, 0x14
    LOGREG ICSR
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
