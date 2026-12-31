@ FPCCR: a load and a store of each width at each place, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, FPCCR, 0, 0x40000518
    READ ldr.w, FPCCR, 0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    WRITE str.w, FPCCR, 0, 0x90000223
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    READ ldrh.w, FPCCR, 0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    WRITE strh.w, FPCCR, 0, 0x223
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    READ ldrh.w, FPCCR, 2
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    WRITE strh.w, FPCCR, 2, 0x9000
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    READ ldrb.w, FPCCR, 0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    WRITE strb.w, FPCCR, 0, 0x23
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    READ ldrb.w, FPCCR, 1
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    WRITE strb.w, FPCCR, 1, 0x2
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    READ ldrb.w, FPCCR, 2
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    WRITE strb.w, FPCCR, 2, 0xFF
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    READ ldrb.w, FPCCR, 3
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    WRITE strb.w, FPCCR, 3, 0x90
    LOGREG FPCCR
    bx lr
