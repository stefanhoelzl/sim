@ SHPR3: a single fault, which alone shows BFAR.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    READ ldrb.w, SHPR3, 3
    svc #0
    LOGREG SHPR3
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
