@ SHPR2: a load and a store of each width at each place that the width doesn't divide, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, SHPR2, 0, 0x40000000
    READ ldr.w, SHPR2, 1
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    WRITE str.w, SHPR2, 1, 0xB796A5
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    READ ldr.w, SHPR2, 2
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    WRITE str.w, SHPR2, 2, 0xB796
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    READ ldr.w, SHPR2, 3
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    WRITE str.w, SHPR2, 3, 0xB7
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    READ ldrh.w, SHPR2, 1
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    WRITE strh.w, SHPR2, 1, 0xFFFF
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    READ ldrh.w, SHPR2, 3
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    WRITE strh.w, SHPR2, 3, 0xB7
    LOGREG SHPR2
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
