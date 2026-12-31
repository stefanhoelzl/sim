@ FPCCR: a load and a store of each width at each place, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    WRITE str.w, FPCCR, 0, 0x40000518
    SPECIAL control, 1
    READ ldr.w, FPCCR, 0
    svc #0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    SPECIAL control, 1
    WRITE str.w, FPCCR, 0, 0x90000223
    svc #0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    SPECIAL control, 1
    READ ldrh.w, FPCCR, 0
    svc #0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    SPECIAL control, 1
    WRITE strh.w, FPCCR, 0, 0x223
    svc #0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    SPECIAL control, 1
    READ ldrh.w, FPCCR, 2
    svc #0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    SPECIAL control, 1
    WRITE strh.w, FPCCR, 2, 0x9000
    svc #0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    SPECIAL control, 1
    READ ldrb.w, FPCCR, 0
    svc #0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    SPECIAL control, 1
    WRITE strb.w, FPCCR, 0, 0x23
    svc #0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    SPECIAL control, 1
    READ ldrb.w, FPCCR, 1
    svc #0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    SPECIAL control, 1
    WRITE strb.w, FPCCR, 1, 0x2
    svc #0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    SPECIAL control, 1
    READ ldrb.w, FPCCR, 2
    svc #0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    SPECIAL control, 1
    WRITE strb.w, FPCCR, 2, 0xFF
    svc #0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    SPECIAL control, 1
    READ ldrb.w, FPCCR, 3
    svc #0
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x40000518
    SPECIAL control, 1
    WRITE strb.w, FPCCR, 3, 0x90
    svc #0
    LOGREG FPCCR
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
