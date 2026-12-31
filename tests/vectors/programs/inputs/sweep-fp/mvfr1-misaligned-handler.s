@ MVFR1: a load and a store of each width at each place that the width doesn't divide, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    READ ldr.w, MVFR1, 1
    LOGREG MVFR1
    WRITE str.w, MVFR1, 1, 0xFFFFFFFF
    LOGREG MVFR1
    READ ldr.w, MVFR1, 2
    LOGREG MVFR1
    WRITE str.w, MVFR1, 2, 0xFFFFFFFF
    LOGREG MVFR1
    READ ldr.w, MVFR1, 3
    LOGREG MVFR1
    WRITE str.w, MVFR1, 3, 0xFFFFFFFF
    LOGREG MVFR1
    READ ldrh.w, MVFR1, 1
    LOGREG MVFR1
    WRITE strh.w, MVFR1, 1, 0xFFFF
    LOGREG MVFR1
    READ ldrh.w, MVFR1, 3
    LOGREG MVFR1
    WRITE strh.w, MVFR1, 3, 0xFFFF
    LOGREG MVFR1
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
