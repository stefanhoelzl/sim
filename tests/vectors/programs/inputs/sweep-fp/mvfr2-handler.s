@ MVFR2: a load and a store of each width at each place, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    READ ldr.w, MVFR2, 0
    LOGREG MVFR2
    WRITE str.w, MVFR2, 0, 0xFFFFFFFF
    LOGREG MVFR2
    READ ldrh.w, MVFR2, 0
    LOGREG MVFR2
    WRITE strh.w, MVFR2, 0, 0xFFFF
    LOGREG MVFR2
    READ ldrh.w, MVFR2, 2
    LOGREG MVFR2
    WRITE strh.w, MVFR2, 2, 0xFFFF
    LOGREG MVFR2
    READ ldrb.w, MVFR2, 0
    LOGREG MVFR2
    WRITE strb.w, MVFR2, 0, 0xFF
    LOGREG MVFR2
    READ ldrb.w, MVFR2, 1
    LOGREG MVFR2
    WRITE strb.w, MVFR2, 1, 0xFF
    LOGREG MVFR2
    READ ldrb.w, MVFR2, 2
    LOGREG MVFR2
    WRITE strb.w, MVFR2, 2, 0xFF
    LOGREG MVFR2
    READ ldrb.w, MVFR2, 3
    LOGREG MVFR2
    WRITE strb.w, MVFR2, 3, 0xFF
    LOGREG MVFR2
    bx lr
