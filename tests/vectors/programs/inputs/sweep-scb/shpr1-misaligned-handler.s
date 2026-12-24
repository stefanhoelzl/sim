@ SHPR1: a load and a store of each width at each place that the width doesn't divide, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, SHPR1, 0, 0x302010
    READ ldr.w, SHPR1, 1
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    WRITE str.w, SHPR1, 1, 0xB796A5
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    READ ldr.w, SHPR1, 2
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    WRITE str.w, SHPR1, 2, 0xB796
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    READ ldr.w, SHPR1, 3
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    WRITE str.w, SHPR1, 3, 0xFFFFFFFF
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    READ ldrh.w, SHPR1, 1
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    WRITE strh.w, SHPR1, 1, 0x96A5
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    READ ldrh.w, SHPR1, 3
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    WRITE strh.w, SHPR1, 3, 0xFFFF
    LOGREG SHPR1
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
