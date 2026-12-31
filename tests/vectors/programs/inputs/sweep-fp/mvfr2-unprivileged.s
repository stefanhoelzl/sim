@ MVFR2: a load and a store of each width at each place, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    SPECIAL control, 1
    READ ldr.w, MVFR2, 0
    svc #0
    LOGREG MVFR2
    SPECIAL control, 1
    WRITE str.w, MVFR2, 0, 0xFFFFFFFF
    svc #0
    LOGREG MVFR2
    SPECIAL control, 1
    READ ldrh.w, MVFR2, 0
    svc #0
    LOGREG MVFR2
    SPECIAL control, 1
    WRITE strh.w, MVFR2, 0, 0xFFFF
    svc #0
    LOGREG MVFR2
    SPECIAL control, 1
    READ ldrh.w, MVFR2, 2
    svc #0
    LOGREG MVFR2
    SPECIAL control, 1
    WRITE strh.w, MVFR2, 2, 0xFFFF
    svc #0
    LOGREG MVFR2
    SPECIAL control, 1
    READ ldrb.w, MVFR2, 0
    svc #0
    LOGREG MVFR2
    SPECIAL control, 1
    WRITE strb.w, MVFR2, 0, 0xFF
    svc #0
    LOGREG MVFR2
    SPECIAL control, 1
    READ ldrb.w, MVFR2, 1
    svc #0
    LOGREG MVFR2
    SPECIAL control, 1
    WRITE strb.w, MVFR2, 1, 0xFF
    svc #0
    LOGREG MVFR2
    SPECIAL control, 1
    READ ldrb.w, MVFR2, 2
    svc #0
    LOGREG MVFR2
    SPECIAL control, 1
    WRITE strb.w, MVFR2, 2, 0xFF
    svc #0
    LOGREG MVFR2
    SPECIAL control, 1
    READ ldrb.w, MVFR2, 3
    svc #0
    LOGREG MVFR2
    SPECIAL control, 1
    WRITE strb.w, MVFR2, 3, 0xFF
    svc #0
    LOGREG MVFR2
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
