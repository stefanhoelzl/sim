@ CPACR: a load and a store of each width at each place that the width doesn't divide, in privileged Thread mode.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    cpsid i
    WRITE str.w, CPACR, 0, 0x500000
    READ ldr.w, CPACR, 1
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    WRITE str.w, CPACR, 1, 0xF000
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    READ ldr.w, CPACR, 2
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    WRITE str.w, CPACR, 2, 0xF0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    READ ldr.w, CPACR, 3
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    WRITE str.w, CPACR, 3, 0xFFFFFFFF
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    READ ldrh.w, CPACR, 1
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    WRITE strh.w, CPACR, 1, 0xF000
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    READ ldrh.w, CPACR, 3
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    WRITE strh.w, CPACR, 3, 0xFFFF
    LOGREG CPACR
    END 0
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
