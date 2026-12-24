@ SHPR3: a load and a store of each width at each place that the width doesn't divide, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, SHPR3, 0, 0x40300010
    READ ldr.w, SHPR3, 1
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    WRITE str.w, SHPR3, 1, 0xB796A5
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    READ ldr.w, SHPR3, 2
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    WRITE str.w, SHPR3, 2, 0xB796
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    READ ldr.w, SHPR3, 3
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    WRITE str.w, SHPR3, 3, 0xB7
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    READ ldrh.w, SHPR3, 1
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    WRITE strh.w, SHPR3, 1, 0x96A5
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    READ ldrh.w, SHPR3, 3
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    WRITE strh.w, SHPR3, 3, 0xB7
    LOGREG SHPR3
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
