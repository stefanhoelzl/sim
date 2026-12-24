@ SHPR1: a load and a store of each width at each place that the width doesn't divide, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, SHPR1, 0, 0x302010
    SPECIAL control, 1
    READ ldr.w, SHPR1, 1
    svc #0
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    SPECIAL control, 1
    WRITE str.w, SHPR1, 1, 0xB796A5
    svc #0
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    SPECIAL control, 1
    READ ldr.w, SHPR1, 2
    svc #0
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    SPECIAL control, 1
    WRITE str.w, SHPR1, 2, 0xB796
    svc #0
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    SPECIAL control, 1
    READ ldr.w, SHPR1, 3
    svc #0
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    SPECIAL control, 1
    WRITE str.w, SHPR1, 3, 0xFFFFFFFF
    svc #0
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    SPECIAL control, 1
    READ ldrh.w, SHPR1, 1
    svc #0
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    SPECIAL control, 1
    WRITE strh.w, SHPR1, 1, 0x96A5
    svc #0
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    SPECIAL control, 1
    READ ldrh.w, SHPR1, 3
    svc #0
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x302010
    SPECIAL control, 1
    WRITE strh.w, SHPR1, 3, 0xFFFF
    svc #0
    LOGREG SHPR1
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
