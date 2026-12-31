@ FPDSCR: a single fault, which alone shows BFAR.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    READ ldrb.w, FPDSCR, 3
    svc #0
    LOGREG FPDSCR
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
