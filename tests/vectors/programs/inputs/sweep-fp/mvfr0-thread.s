@ MVFR0: a load and a store of each width at each place, in privileged Thread mode.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    cpsid i
    READ ldr.w, MVFR0, 0
    LOGREG MVFR0
    WRITE str.w, MVFR0, 0, 0xFFFFFFFF
    LOGREG MVFR0
    READ ldrh.w, MVFR0, 0
    LOGREG MVFR0
    WRITE strh.w, MVFR0, 0, 0xFFFF
    LOGREG MVFR0
    READ ldrh.w, MVFR0, 2
    LOGREG MVFR0
    WRITE strh.w, MVFR0, 2, 0xFFFF
    LOGREG MVFR0
    READ ldrb.w, MVFR0, 0
    LOGREG MVFR0
    WRITE strb.w, MVFR0, 0, 0xFF
    LOGREG MVFR0
    READ ldrb.w, MVFR0, 1
    LOGREG MVFR0
    WRITE strb.w, MVFR0, 1, 0xFF
    LOGREG MVFR0
    READ ldrb.w, MVFR0, 2
    LOGREG MVFR0
    WRITE strb.w, MVFR0, 2, 0xFF
    LOGREG MVFR0
    READ ldrb.w, MVFR0, 3
    LOGREG MVFR0
    WRITE strb.w, MVFR0, 3, 0xFF
    LOGREG MVFR0
    END 0
