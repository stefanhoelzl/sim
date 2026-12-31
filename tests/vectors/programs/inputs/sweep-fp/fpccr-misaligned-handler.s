@ FPCCR: a load and a store of each width at each place that the width doesn't divide, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, FPCCR, 0, 0x40000518
    READ ldr.w, FPCCR, 1
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    WRITE str.w, FPCCR, 1, 0x900002
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    READ ldr.w, FPCCR, 2
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    WRITE str.w, FPCCR, 2, 0x9000
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    READ ldr.w, FPCCR, 3
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    WRITE str.w, FPCCR, 3, 0x90
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    READ ldrh.w, FPCCR, 1
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    WRITE strh.w, FPCCR, 1, 0x2
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    READ ldrh.w, FPCCR, 3
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    WRITE strh.w, FPCCR, 3, 0x90
    LOGREG FPCCR
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
