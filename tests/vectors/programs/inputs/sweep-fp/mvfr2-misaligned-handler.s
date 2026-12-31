@ MVFR2: a load and a store of each width at each place that the width doesn't divide, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    READ ldr.w, MVFR2, 1
    LOGREG MVFR2
    WRITE str.w, MVFR2, 1, 0xFFFFFFFF
    LOGREG MVFR2
    READ ldr.w, MVFR2, 2
    LOGREG MVFR2
    WRITE str.w, MVFR2, 2, 0xFFFFFFFF
    LOGREG MVFR2
    READ ldr.w, MVFR2, 3
    LOGREG MVFR2
    WRITE str.w, MVFR2, 3, 0xFFFFFFFF
    LOGREG MVFR2
    READ ldrh.w, MVFR2, 1
    LOGREG MVFR2
    WRITE strh.w, MVFR2, 1, 0xFFFF
    LOGREG MVFR2
    READ ldrh.w, MVFR2, 3
    LOGREG MVFR2
    WRITE strh.w, MVFR2, 3, 0xFFFF
    LOGREG MVFR2
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
