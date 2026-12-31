@ MVFR0: a load and a store of each width at each place that the width doesn't divide, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    READ ldr.w, MVFR0, 1
    LOGREG MVFR0
    WRITE str.w, MVFR0, 1, 0xFFFFFFFF
    LOGREG MVFR0
    READ ldr.w, MVFR0, 2
    LOGREG MVFR0
    WRITE str.w, MVFR0, 2, 0xFFFFFFFF
    LOGREG MVFR0
    READ ldr.w, MVFR0, 3
    LOGREG MVFR0
    WRITE str.w, MVFR0, 3, 0xFFFFFFFF
    LOGREG MVFR0
    READ ldrh.w, MVFR0, 1
    LOGREG MVFR0
    WRITE strh.w, MVFR0, 1, 0xFFFF
    LOGREG MVFR0
    READ ldrh.w, MVFR0, 3
    LOGREG MVFR0
    WRITE strh.w, MVFR0, 3, 0xFFFF
    LOGREG MVFR0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
